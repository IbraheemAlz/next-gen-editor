//! Issue #445 — a document that has a password is saved with it.
//!
//! The ZIP of the document goes, encrypted, into a compound file
//! ([`super::cfb_write`]) as [MS-OFFCRYPTO] 2.3.4 says, in the way Word itself
//! has written it since 2013: *agile* encryption with AES-256 in CBC mode and
//! SHA-512, 100 000 rounds over the password.
//!
//! ```text
//! password ─► key ─► wraps a random key ─► encrypts the ZIP (EncryptedPackage)
//!                                      └─► encrypts the HMAC over it
//! ```
//!
//! Both salts, the verifier, the package's key and the HMAC's key are new
//! random numbers for every save, from the platform (`getrandom`: the
//! browser's `crypto.getRandomValues`). Without them nothing is written.
//!
//! The `\x06DataSpaces` storage says once more, in structures of their own,
//! that the package is encrypted (2.1, 2.3.4.1 - 2.3.4.3). Office writes it
//! and other readers look for it.

use super::cfb_write::{Object, compound_file};
use super::offcrypto::{
    AesKey, BLOCK_HMAC_KEY, BLOCK_HMAC_VALUE, BLOCK_KEY, BLOCK_VERIFIER_HASH, BLOCK_VERIFIER_INPUT,
    HashAlg, SEGMENT,
};
use crate::error::DocxError;

/// The rounds over a password, as many as Office's.
const SPIN_COUNT: u32 = 100_000;
/// The salt and the block of AES, and the key of AES-256, in bytes.
const SALT: usize = 16;
const BLOCK: usize = 16;
const KEY: usize = 32;

/// The file in which `zip`, a whole package, opens with `password` alone.
pub fn encrypt_package(zip: &[u8], password: &str) -> Result<Vec<u8>, DocxError> {
    let mut platform =
        |bytes: &mut [u8]| getrandom::fill(bytes).map_err(|_| DocxError::NoRandomNumbers);
    agile(zip, password, HashAlg::Sha512, SPIN_COUNT, &mut platform)
}

/// [`encrypt_package`] with the hash, the rounds and the source of the random
/// numbers given (the tests' come out the same every time).
pub(super) fn agile(
    zip: &[u8],
    password: &str,
    hash: HashAlg,
    spin: u32,
    random: &mut dyn FnMut(&mut [u8]) -> Result<(), DocxError>,
) -> Result<Vec<u8>, DocxError> {
    let mut fresh = |len: usize| -> Result<Vec<u8>, DocxError> {
        let mut bytes = vec![0; len];
        random(&mut bytes)?;
        Ok(bytes)
    };
    let key_salt = fresh(SALT)?;
    let password_salt = fresh(SALT)?;
    let verifier = fresh(SALT)?;
    let secret = fresh(KEY)?;
    let hmac_key = fresh(hash.size())?;

    /* 2.3.4.4 / 2.3.4.15: the size, then the ZIP in segments that each start
    a chain of their own. */
    let key = AesKey::new(&secret)?;
    let mut package = Vec::with_capacity(8 + zip.len().next_multiple_of(BLOCK));
    package.extend_from_slice(&(zip.len() as u64).to_le_bytes());
    package.extend_from_slice(zip);
    package.resize(8 + zip.len().next_multiple_of(BLOCK), 0);
    for (i, segment) in package[8..].chunks_mut(SEGMENT).enumerate() {
        let iv = hash.block_iv(&key_salt, &(i as u32).to_le_bytes(), BLOCK);
        key.cbc_encrypt(&iv, segment);
    }

    /* 2.3.4.14: the HMAC is over the stream as it stands in the file. */
    let protected =
        |block: &[u8], data: &[u8]| encrypted(&key, &hash.block_iv(&key_salt, block, BLOCK), data);
    let integrity = [
        protected(&BLOCK_HMAC_KEY, &hmac_key),
        protected(&BLOCK_HMAC_VALUE, &hash.hmac(&hmac_key, &package)),
    ];

    /* 2.3.4.13: what tells a right password from a wrong one, and the
    package's key for the right one. */
    let h = hash.password_hash(&password_salt, password, spin);
    let wrapped = |block: &[u8], data: &[u8]| -> Result<String, DocxError> {
        let key = AesKey::new(&hash.block_key(&h, block, KEY))?;
        Ok(encrypted(&key, &password_salt, data))
    };
    let verifier_input = wrapped(&BLOCK_VERIFIER_INPUT, &verifier)?;
    let verifier_hash = wrapped(&BLOCK_VERIFIER_HASH, &hash.digest(&[&verifier]))?;
    let wrapped_key = wrapped(&BLOCK_KEY, &secret)?;

    let algorithm = format!(
        r#"saltSize="{SALT}" blockSize="{BLOCK}" keyBits="{}" hashSize="{}" cipherAlgorithm="AES" cipherChaining="ChainingModeCBC" hashAlgorithm="{}""#,
        KEY * 8,
        hash.size(),
        hash.name(),
    );
    let descriptor = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            "\r\n",
            r#"<encryption xmlns="http://schemas.microsoft.com/office/2006/encryption" xmlns:p="{password_uri}">"#,
            r#"<keyData {algorithm} saltValue="{key_salt}"/>"#,
            r#"<dataIntegrity encryptedHmacKey="{hmac_key}" encryptedHmacValue="{hmac_value}"/>"#,
            r#"<keyEncryptors><keyEncryptor uri="{password_uri}">"#,
            r#"<p:encryptedKey spinCount="{spin}" {algorithm} saltValue="{password_salt}" "#,
            r#"encryptedVerifierHashInput="{verifier_input}" "#,
            r#"encryptedVerifierHashValue="{verifier_hash}" encryptedKeyValue="{wrapped_key}"/>"#,
            r#"</keyEncryptor></keyEncryptors></encryption>"#,
        ),
        password_uri = "http://schemas.microsoft.com/office/2006/keyEncryptor/password",
        algorithm = algorithm,
        key_salt = engine::base64::encode(&key_salt),
        hmac_key = integrity[0],
        hmac_value = integrity[1],
        spin = spin,
        password_salt = engine::base64::encode(&password_salt),
        verifier_input = verifier_input,
        verifier_hash = verifier_hash,
        wrapped_key = wrapped_key,
    );
    /* 2.3.4.10: version 4.4 and the reserved 0x40. */
    let mut info = vec![4, 0, 4, 0, 0x40, 0, 0, 0];
    info.extend_from_slice(descriptor.as_bytes());

    let spaces = DataSpaces::new();
    Ok(compound_file(&[
        spaces.storage(),
        Object::Stream("EncryptionInfo", &info),
        Object::Stream("EncryptedPackage", &package),
    ]))
}

/// `data`, filled up with zeros to whole blocks, encrypted, in base64.
fn encrypted(key: &AesKey, iv: &[u8], data: &[u8]) -> String {
    let mut padded = data.to_vec();
    padded.resize(data.len().next_multiple_of(BLOCK), 0);
    key.cbc_encrypt(iv, &mut padded);
    engine::base64::encode(&padded)
}

/// The streams of the `\x06DataSpaces` storage.
struct DataSpaces {
    version: Vec<u8>,
    map: Vec<u8>,
    definition: Vec<u8>,
    transform: Vec<u8>,
}

const DATA_SPACE: &str = "StrongEncryptionDataSpace";
const TRANSFORM: &str = "StrongEncryptionTransform";

impl DataSpaces {
    fn new() -> Self {
        /* 2.1.5 DataSpaceVersionInfo: version 1.0 to read, update, write. */
        let mut version = Vec::new();
        push_string(&mut version, "Microsoft.Container.DataSpaces");
        push_numbers(&mut version, &[1, 1, 1]);
        /* 2.1.6 DataSpaceMap: one entry, which says that the stream (0)
        EncryptedPackage is in that data space. */
        let mut entry = Vec::new();
        push_numbers(&mut entry, &[1, 0]);
        push_string(&mut entry, "EncryptedPackage");
        push_string(&mut entry, DATA_SPACE);
        let mut map = Vec::new();
        push_numbers(&mut map, &[8, 1, entry.len() as u32 + 4]);
        map.extend_from_slice(&entry);
        /* 2.1.7 DataSpaceDefinition: the data space is one transform. */
        let mut definition = Vec::new();
        push_numbers(&mut definition, &[8, 1]);
        push_string(&mut definition, TRANSFORM);
        /* 2.1.8 TransformInfoHeader: the length up to the name, the type,
        the id, the name, version 1.0 three times. Then 2.1.9
        EncryptionTransformInfo: no name (2.3.4.3: agile encryption), and what
        Office writes behind it. */
        let mut id = Vec::new();
        push_string(&mut id, "{FF9A3F03-56EF-4613-BDD5-5A41C1D07246}");
        let mut transform = Vec::new();
        push_numbers(&mut transform, &[id.len() as u32 + 8, 1]);
        transform.extend_from_slice(&id);
        push_string(&mut transform, "Microsoft.Container.EncryptionTransform");
        push_numbers(&mut transform, &[1, 1, 1, 0, 0, 0, 4]);
        DataSpaces {
            version,
            map,
            definition,
            transform,
        }
    }

    fn storage(&self) -> Object<'_> {
        let definition = Object::Stream(DATA_SPACE, &self.definition);
        let primary = Object::Stream("\u{6}Primary", &self.transform);
        let transform = Object::Storage(TRANSFORM, vec![primary]);
        Object::Storage(
            "\u{6}DataSpaces",
            vec![
                Object::Stream("Version", &self.version),
                Object::Stream("DataSpaceMap", &self.map),
                Object::Storage("DataSpaceInfo", vec![definition]),
                Object::Storage("TransformInfo", vec![transform]),
            ],
        )
    }
}

fn push_numbers(out: &mut Vec<u8>, numbers: &[u32]) {
    out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
}

/// 2.1.2 UNICODE-LP-P4: the length in bytes, UTF-16, zeros up to a multiple
/// of four.
fn push_string(out: &mut Vec<u8>, text: &str) {
    let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    push_numbers(out, &[units.len() as u32]);
    out.extend_from_slice(&units);
    out.resize(out.len().next_multiple_of(4), 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opc::cfb::CompoundFile;
    use crate::opc::offcrypto::{decrypt_package, test_encrypt};

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The value of the `nth` attribute `name` of a descriptor.
    fn attribute(info: &[u8], name: &str, nth: usize) -> String {
        let text = String::from_utf8(info[8..].to_vec()).expect("the descriptor is text");
        let found = text.split(&format!(" {name}=\"")).nth(nth + 1);
        let value = found.unwrap_or_else(|| panic!("no {name}"));
        value.split('"').next().expect("a value").to_string()
    }

    fn stream(file: &[u8], name: &str) -> Vec<u8> {
        let cf = CompoundFile::parse(file).expect("a compound file");
        cf.stream(name).expect(name).expect(name)
    }

    /// What an implementation of 2.3.4 of its own, written from the text of
    /// the specification over other libraries (Python's hashlib and hmac, the
    /// AES of `cryptography`), made of the same "random" numbers.
    #[test]
    fn the_values_are_those_of_an_independent_implementation() {
        let data: Vec<u8> = (0..5000).map(|i| ((i * 7) % 251) as u8).collect();
        for (hash, package, expected) in [
            (
                HashAlg::Sha512,
                "c4d1c47ab4db4f1eaffc0aabac34d66723703302c4f93213e2aef8aa42335646",
                [
                    "qtSf+TfMZkkIDwbmL2Gsqw==",
                    "h9+iEHnlmusOTZfMhBCoHk0Vwv1X9mmsM4EbtfLJ9yTF0/HnuCNnzLXl5gD2AmlMITSs/BQDyAoN1kNSOnF0eg==",
                    "tDnSVsOYf5id3ClE0MSh5ouiJHQl/qQXd/NcKVYwBpU=",
                    "KIw2R3xkqFoKz6y3cX8j75vrYf/n/zCni2uCRfHDEAXyrOWtUXSo0+o5WdI4KmZhGKmaAGI8mdW6rJj8f+0xOw==",
                    "xyQfCPgOFyl3OWGnEYuHwp7rP54b6JZ4oPw4RFGO0h2cY1Vd0iWl1KSemZCEn4keW3qrknpy0sNDz4QdHGE1rA==",
                ],
            ),
            (
                HashAlg::Sha1,
                "074f3eff238f2fe3f7172ab2221b7dbf031b6197297db2de72bb7cb2a611253b",
                [
                    "IvZnEHLa/Q6CWj9FnHS2wQ==",
                    "PFE/Wx/xHNp6oi0jeLSpkPflo37uUk2DjWd5Hiov1gA=",
                    "rk4mugz6dHeRgf3jtNHWZVLmKI/orWSdTVH49W84ggk=",
                    "y3HEpkoVfbfmNhUp35FpykXWKQhEufUAKVqEJDmXpEk=",
                    "gSpee+gtreE5k+SI2fSK2vaasGcW6omPBeR2DVYUbyk=",
                ],
            ),
        ] {
            let file = test_encrypt::encrypt_agile(&data, "Pässword كلمة", hash, 1000);
            let info = stream(&file, "EncryptionInfo");
            assert_eq!(attribute(&info, "saltValue", 0), "B2IBFAuWpWhPCon8076t0A==");
            assert_eq!(attribute(&info, "saltValue", 1), "l7IR5JvmtTjfWpnMYw69oA==");
            let names = [
                "encryptedVerifierHashInput",
                "encryptedVerifierHashValue",
                "encryptedKeyValue",
                "encryptedHmacKey",
                "encryptedHmacValue",
            ];
            for (name, value) in names.iter().zip(expected) {
                assert_eq!(attribute(&info, name, 0), value, "{hash:?} {name}");
            }
            let written = stream(&file, "EncryptedPackage");
            assert_eq!(hex(&HashAlg::Sha256.digest(&[&written])), package);
        }
    }

    /// A saved document opens with its password only, and no two saves have a
    /// salt, a key or a byte of the content in common.
    #[test]
    fn every_save_has_numbers_of_its_own() {
        let zip = crate::test_fixtures::docx_with_body("<w:p><w:r><w:t>one</w:t></w:r></w:p>");
        let files = [(); 2].map(|_| encrypt_package(&zip, "a long password").expect("encrypts"));
        for file in &files {
            let opened = decrypt_package(file, "a long password", u64::MAX);
            assert_eq!(opened.expect("opens"), zip);
            assert!(matches!(
                decrypt_package(file, "A long password", u64::MAX),
                Err(DocxError::WrongPassword)
            ));
            let info = stream(file, "EncryptionInfo");
            assert_eq!(attribute(&info, "spinCount", 0), "100000");
            assert_eq!(attribute(&info, "keyBits", 0), "256");
            assert_eq!(attribute(&info, "hashAlgorithm", 1), "SHA512");
        }
        let infos = files.each_ref().map(|f| stream(f, "EncryptionInfo"));
        for (name, nth) in [
            ("saltValue", 0),
            ("saltValue", 1),
            ("encryptedVerifierHashInput", 0),
            ("encryptedKeyValue", 0),
            ("encryptedHmacKey", 0),
            ("encryptedHmacValue", 0),
        ] {
            let [a, b] = infos.each_ref().map(|info| attribute(info, name, nth));
            assert_ne!(a, b, "{name}");
        }
        let [a, b] = files.each_ref().map(|f| stream(f, "EncryptedPackage"));
        assert_eq!(a[..8], b[..8], "the size of the ZIP");
        assert_ne!(a[8..24], b[8..24]);
    }

    /// Without random numbers there is no file, and nothing says what was in
    /// the document or what its password is.
    #[test]
    fn no_random_numbers_is_no_file() {
        let mut none = |_: &mut [u8]| Err(DocxError::NoRandomNumbers);
        let refused = agile(b"PK", "pass", HashAlg::Sha512, 1, &mut none);
        assert!(matches!(refused, Err(DocxError::NoRandomNumbers)));
    }

    /// The structures of 2.1, byte for byte as Word writes them.
    #[test]
    fn the_data_spaces_are_word_s() {
        let spaces = DataSpaces::new();
        for (written, word) in [
            (
                &spaces.version,
                "3c0000004d006900630072006f0073006f00660074002e0043006f006e007400610069006e00\
                 650072002e004400610074006100530070006100630065007300010000000100000001000000",
            ),
            (
                &spaces.map,
                "08000000010000006800000001000000000000002000000045006e0063007200790070007400\
                 650064005000610063006b00610067006500320000005300740072006f006e00670045006e00\
                 6300720079007000740069006f006e004400610074006100530070006100630065000000",
            ),
            (
                &spaces.definition,
                "0800000001000000320000005300740072006f006e00670045006e0063007200790070007400\
                 69006f006e005400720061006e00730066006f0072006d000000",
            ),
            (
                &spaces.transform,
                "58000000010000004c0000007b00460046003900410033004600300033002d00350036004500\
                 46002d0034003600310033002d0042004400440035002d003500410034003100430031004400\
                 300037003200340036007d004e0000004d006900630072006f0073006f00660074002e004300\
                 6f006e007400610069006e00650072002e0045006e006300720079007000740069006f006e00\
                 5400720061006e00730066006f0072006d000000010000000100000001000000000000000000\
                 00000000000004000000",
            ),
        ] {
            assert_eq!(hex(written), word);
        }
    }
}
