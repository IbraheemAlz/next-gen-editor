//! Issue #582 — a document with a password opens with it, and only with it.
//! The expected numbers come from elsewhere: RFC 1321, RFC 6229, Python's
//! `hashlib` and `cryptography`, `msoffcrypto-tool` and LibreOffice.

use super::rc4::{SINES, md5, turn};
use super::{Check, Keys, unlock, xor};
use crate::describe::{assert_same, assert_survives_a_save};
use crate::test_builder::art::{ShapeSpec, inline_picture, picture};
use crate::test_builder::protect::{Protection, Scheme};
use crate::test_builder::{DocSpec, Para, build, run, sprm, streams, styled_sample};
use crate::{DocError, read_doc, read_doc_with_password};

const SCHEMES: [Scheme; 5] = [
    Scheme::Xor,
    Scheme::Rc4,
    Scheme::CryptoApi(40),
    Scheme::CryptoApi(56),
    Scheme::CryptoApi(128),
];

fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u32> = text.chars().filter_map(|c| c.to_digit(16)).collect();
    digits.chunks(2).map(|d| (d[0] * 16 + d[1]) as u8).collect()
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Every stream longer than a few blocks: 40 formatted paragraphs, and a picture
/// in the Data stream.
fn plain() -> DocSpec {
    let mut spec = styled_sample();
    for i in 0..40 {
        let text = format!("Secret line {i}, the figures of the year");
        let bold = run(" in bold", sprm::bold(true));
        spec.paragraphs
            .push(Para::new(vec![run(&text, Vec::new()), bold], Vec::new()));
    }
    let file = [b"\x89PNG\r\n\x1a\n", &[b'p'; 2000][..]].concat();
    let shape = ShapeSpec::default();
    let size = (1440, 1440);
    spec.data = inline_picture(size, (1000, 1000), &shape, &picture(0xF01E, &file));
    spec.paragraphs
        .push(Para::new(vec![run("\u{1}", sprm::picture(0))], Vec::new()));
    spec
}

fn protected(scheme: Scheme, password: &str) -> DocSpec {
    DocSpec {
        password: Some(Protection::new(scheme, password)),
        ..plain()
    }
}

#[test]
fn the_password_opens_the_document_and_nothing_else_does() {
    let open = build(&plain());
    let expected = read_doc(&open).expect("opens");
    assert!(!expected.had_password);
    let readable = |file: &[u8]| {
        let find = |text: &[u8]| file.windows(text.len()).any(|w| w == text);
        find(b"Secret line") || find(&utf16("Quote Char")) || find(&[b'p'; 64])
    };
    assert!(readable(&open));

    for scheme in SCHEMES {
        let file = build(&protected(scheme, "Pass word 97"));
        assert!(!readable(&file), "{scheme:?}");
        assert_eq!(read_doc(&file).unwrap_err(), DocError::Encrypted);
        for wrong in ["", "pass word 97", "Pass word 9", "Pass word 97 "] {
            let refused = read_doc_with_password(&file, Some(wrong)).unwrap_err();
            assert_eq!(refused, DocError::WrongPassword, "{scheme:?} {wrong:?}");
        }
        let import = read_doc_with_password(&file, Some("Pass word 97")).expect("opens");
        assert!(import.had_password, "{scheme:?}");
        assert_eq!(import.not_imported, expected.not_imported);
        assert_same(&expected.document, &import.document);
        assert_eq!(import.document.media.len(), 1, "{scheme:?}");
    }
    assert_survives_a_save(&expected.document);
}

#[test]
fn a_document_without_a_password_does_not_look_at_one() {
    let import = read_doc_with_password(&build(&plain()), Some("any")).expect("opens");
    assert!(!import.had_password);
}

/// LibreOffice stores the first 15 characters of a longer password.
#[test]
fn a_password_cut_by_the_writer_opens_with_the_whole_one() {
    let typed = "abcdefghijklmnopqrst";
    for scheme in SCHEMES {
        let file = build(&protected(scheme, &typed[..15]));
        assert!(read_doc_with_password(&file, Some(typed)).is_ok());
        let short = read_doc_with_password(&file, Some(&typed[..14]));
        assert_eq!(short.unwrap_err(), DocError::WrongPassword, "{scheme:?}");
    }
    let long = build(&protected(Scheme::CryptoApi(128), typed));
    assert!(read_doc_with_password(&long, Some(typed)).is_ok());
    let cut = read_doc_with_password(&long, Some(&typed[..15]));
    assert_eq!(cut.unwrap_err(), DocError::WrongPassword);
}

#[test]
fn libreoffices_encryption_header_knows_its_password() {
    let ours = hex("010001003349303f75894ae70bb7e934a56a3bf6b8224c211bddb8ec\
         d514720d30d018b4e20f6de1f6b8987cf33d4a02d261e4dc");
    let opens = |header: &[u8], password| unlock(header, password).expect("a header").is_some();
    assert!(opens(&ours, "pass"));
    assert!(!opens(&ours, "Pass"));
    let unicode = hex("010001005f02d9e545550072717db8ea44676c53b80cb43ad3f72253\
         820c3c2a0731fd662e528bde814c5919c72ec6267b2a4500");
    assert!(opens(&unicode, "كلمة Ünï"));
    assert!(!opens(&unicode, "كلمة Uni"));
}

#[test]
fn keys_are_those_of_the_specification() {
    let salt: Vec<u8> = (0x10..0x20).collect();
    let verifier: Vec<u8> = (0xA0..0xB0).collect();
    let password = utf16("Passwort كلمة");
    let cases = [
        (
            None,
            "8a718e5833a5817697c07969c453df20cb2cd8325de37db82797a8c6ba381a6d",
            "1936c61edc7fc879109ebaa503f1e0f2",
        ),
        (
            Some(5),
            "50b3ea2804886ea2867037f92fc299829e0f73cda6a4e4e496751b3d5c00109fc87b8b65",
            "d1f2a4e17e55577bc8a6b95c797a2176",
        ),
        (
            Some(7),
            "c27b180a8236a828548d9aeb44e7c922e2dcaf18de615570324940dfd1bff8a4a3dc0141",
            "b37c84a19c770979bd360a42ffd467ce",
        ),
        (
            Some(16),
            "d80643e22166e2d1897ae4f6c3000eac20d404487cf1bafc61be618fe8fd86a6a4804187",
            "d47cf872b87b87d1707244a1f9cce66f",
        ),
    ];
    for (key_len, check, block_3) in cases {
        let keys = Keys::new(&salt, &password, key_len);
        let mut both = [&verifier[..], &keys.digest(&verifier)].concat();
        keys.turn_verifier(&mut both);
        assert_eq!(both, hex(check), "{key_len:?}");
        let check = Check {
            salt: &salt,
            verifier: &both[..16],
            verifier_hash: &both[16..],
            key_len,
        };
        assert!(check.opens(&keys));
        /* The fourth 512 bytes, with 20 readable ones in front. */
        let mut stream = vec![0; 3 * 512 + 16];
        super::Cipher::Rc4(keys).apply(&mut stream, 20);
        assert_eq!(stream[..20], [0; 20]);
        assert_eq!(stream[3 * 512..], hex(block_3), "{key_len:?}");
    }
}

#[test]
fn rc4_is_that_of_rfc_6229() {
    for (key, at_0, at_240) in [
        (
            "0102030405",
            "b2396305f03dc027ccc3524a0a1118a8",
            "28cb1132c96ce286421dcaadb8b69eae",
        ),
        (
            "0102030405060708090a0b0c0d0e0f10",
            "9ac7cc9a609d1ef7b2932899cde41b97",
            "065902e4b620f6cc36c8589f66432f2b",
        ),
    ] {
        let mut bytes = [0; 256];
        turn(&mut bytes, 0, &hex(key));
        assert_eq!(bytes[..16], hex(at_0));
        assert_eq!(bytes[240..], hex(at_240));
        /* What stands in front of `from` stays, and counts. */
        let mut later = [0; 256];
        turn(&mut later, 240, &hex(key));
        assert_eq!(later[..240], [0; 240]);
        assert_eq!(later[240..], bytes[240..]);
    }
}

#[test]
fn md5_is_that_of_rfc_1321() {
    for (i, sine) in SINES.into_iter().enumerate() {
        let exact = ((i + 1) as f64).sin().abs() * 4_294_967_296.0;
        assert_eq!(sine, exact as u32, "{i}");
    }
    assert_eq!(
        md5(b"message digest")[..],
        hex("f96b697d7cb7938d525a2f31aaf161d0")
    );
    let counted: Vec<u8> = (0..336).map(|i| (i % 251) as u8).collect();
    for (len, hash) in [
        (0, "d41d8cd98f00b204e9800998ecf8427e"),
        (55, "6912ee65fff2d9f9ce2508cddf8bcda0"),
        (56, "51fdd1acda72405dfdfa03fcb85896d7"),
        (63, "48a6295221902e8e0938f773a7185e72"),
        (64, "b2d3f56bc197fd985d5965079b5e7148"),
        (119, "1c772251899a7ff007400b888d6b2042"),
        (336, "003d882b0229e8f109622e85feab4669"),
    ] {
        assert_eq!(md5(&counted[..len])[..], hex(hash), "{len}");
    }
}

#[test]
fn xor_obfuscation_is_that_of_the_specification() {
    for (password, l_key, mix) in [
        ("a", 0x9d77_ce88, "0b134431e6314412fbcee449bb113cce"),
        ("abc", 0x514a_cc1a, "95999475da577857da7465a87a2f2577"),
        ("pass", 0x7910_cb83, "300cb105d543f7e1f743d4fc08e38fbc"),
        /* The password Excel stores for "read only": 59 B3 0A 9A in the file. */
        (
            "VelvetSweatshop",
            0xb359_9a0a,
            "876b9ae21ee305621e699660986e9404",
        ),
    ] {
        let found = xor::unlock(l_key, password).expect(password);
        assert_eq!(found[..], hex(mix), "{password}");
        assert_eq!(xor::unlock(l_key ^ 1, password), None);
        assert_eq!(xor::unlock(l_key ^ 0x10000, password), None);
    }
    /* A byte that is 0, or would become 0, stays: so the same call turns the
    bytes back. */
    let mix = [7; 16];
    let mut bytes: Vec<u8> = (0..=255).collect();
    xor::turn(&mut bytes, 0, &mix);
    assert_eq!(bytes[..10], [0, 6, 5, 4, 3, 2, 1, 7, 15, 14]);
    xor::turn(&mut bytes, 0, &mix);
    assert_eq!(bytes, (0..=255).collect::<Vec<u8>>());
}

/// 2.3.7.4: "When reading files, both methods MUST be tried".
#[test]
fn a_password_that_is_not_ascii_opens_an_obfuscated_document_either_way() {
    let l_key = |bytes: &[u8]| xor::verifier(xor::key(bytes).expect("a key"), bytes);
    /* U+20AC: 0x80 in Windows-1252, 0xAC its low byte. U+0100: no character of
    Windows-1252, its low byte is 0. */
    assert!(xor::unlock(l_key(&[0x80, b'1']), "€1").is_some());
    assert!(xor::unlock(l_key(&[0xAC, b'1']), "€1").is_some());
    assert!(xor::unlock(l_key(&[0x01, b'1']), "Ā1").is_some());
    assert!(xor::unlock(l_key(b"?1"), "Ā1").is_none());
}

/// The header of a CryptoAPI document with the 32-bit word `i` set to `value`.
fn header_with(i: usize, value: u32) -> Vec<u8> {
    let (_, table) = streams(&protected(Scheme::CryptoApi(128), "pass"));
    let size = u32::from_le_bytes([table[8], table[9], table[10], table[11]]);
    let mut header = table[..12 + size as usize + 60].to_vec();
    header[4 * i..4 * i + 4].copy_from_slice(&value.to_le_bytes());
    header
}

#[test]
fn a_header_nobody_knows_is_named_and_a_damaged_one_too() {
    assert!(matches!(unlock(&header_with(3, 0xC), "pass"), Ok(Some(_))));
    let what = |header: &[u8]| match unlock(header, "pass") {
        Err(DocError::UnsupportedEncryption(what)) => what,
        Err(e) => panic!("{e}"),
        Ok(keys) => panic!("{}", keys.is_some()),
    };
    /* The words: version, flags, size, then the EncryptionHeader. */
    assert_eq!(what(&header_with(0, 0x0003_0004)), "extensible encryption");
    assert_eq!(what(&header_with(0, 0x0004_0004)), "version 4.4");
    assert_eq!(what(&header_with(3, 0x14)), "a key provider of its own");
    let aes = "algorithm 0x6801 with hash 0x8004";
    assert_eq!(what(&header_with(3, 0x24)), aes);
    let aes = "algorithm 0x660E with hash 0x8004";
    assert_eq!(what(&header_with(5, 0x660E)), aes);
    assert_eq!(what(&header_with(7, 256)), "RC4 with a key of 256 bits");
    assert_eq!(what(&header_with(7, 44)), "RC4 with a key of 44 bits");
    /* 0 bits are 40, and 0 algorithms what the flags say. */
    assert!(matches!(unlock(&header_with(7, 0), "pass"), Ok(None)));
    assert!(matches!(unlock(&header_with(5, 0), "pass"), Ok(Some(_))));

    let whole = header_with(3, 0xC);
    let old = streams(&protected(Scheme::Rc4, "pass")).1;
    for header in [&whole[..], &old[..52]] {
        for len in 0..header.len() {
            let cut = unlock(&header[..len], "pass").err().expect("refused");
            assert!(matches!(cut, DocError::Malformed { .. }), "{len}: {cut}");
        }
    }
    for size in [u32::MAX, u32::MAX - 12, 0x7FFF_FFFF, 1000] {
        let refused = unlock(&header_with(2, size), "pass").err();
        assert!(matches!(refused, Some(DocError::Malformed { .. })));
    }

    /* A header said to be longer than its stream, named with it. */
    let (mut word, table) = streams(&protected(Scheme::Rc4, "pass"));
    word[0x0E..0x12].copy_from_slice(&u32::MAX.to_le_bytes());
    let file =
        format_docx::opc::cfb::test_writer::build(&[("WordDocument", &word), ("1Table", &table)]);
    let refused = read_doc_with_password(&file, Some("pass")).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "1Table: EncryptionHeader: 4294967295 bytes, past the stream's end"
    );
}

/// Bytes changed anywhere in a protected document: refused or read, never a
/// panic, and no word of it in an error.
#[test]
fn a_damaged_protected_document_never_panics() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    for scheme in SCHEMES {
        let file = build(&protected(scheme, "pass"));
        for _ in 0..200 {
            let mut damaged = file.clone();
            for _ in 0..1 + next(6) {
                let at = 512 + next(damaged.len() - 512);
                damaged[at] = next(256) as u8;
            }
            if let Err(e) = read_doc_with_password(&damaged, Some("pass")) {
                assert!(!e.to_string().contains("pass word"), "{e}");
            }
        }
    }
}
