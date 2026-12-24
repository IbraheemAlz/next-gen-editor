//! Issue #447 — the password of a protected document
//! (`<w:documentProtection>`, ECMA-376 Part 1 §17.15.1.29).
//!
//! It opens nothing: the text of such a file is there for everybody to read,
//! and the password only keeps an editor from changing it.
//!
//! ```text
//! "Example" ─► 32 bits ─► "7EEDCE64" ─► H(salt ‖ it) ─► H(h ‖ round) … ─► w:hash
//! ```
//!
//! What is hashed is not what was typed but the hash of Word's old files
//! ([`super::old_password`]), its lowest byte first, in capital hex digits as
//! UTF-16. So only the first 15 characters count. The number of a round stands
//! BEHIND the hash here, in front of it in an encrypted file
//! ([`super::offcrypto`]).

use engine::{DocumentProtection, ProtectionEdit};

use super::offcrypto::HashAlg;
use super::old_password::{low_bytes, verifier, xor_key};
use crate::error::DocxError;

/// Word's rounds and salt.
const ROUNDS: u32 = 100_000;
const SALT: usize = 16;

/// The most rounds a file gets, ten times Word's. It may ask for thousands of
/// millions, and nothing else happens while they are counted.
pub const MAX_PROTECTION_ROUNDS: u32 = 1_000_000;

/// Why nobody can say whether a password is the right one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uncheckable {
    /// A hash that is not known here, or a hash or salt that is no base64.
    Method,
    /// More than [`MAX_PROTECTION_ROUNDS`].
    Rounds,
}

/// Whether `password` is the one `protection` was made with.
pub fn opens_protection(
    protection: &DocumentProtection,
    password: &str,
) -> Result<bool, Uncheckable> {
    let decoded = |text: &Option<String>| {
        engine::base64::decode(text.as_deref().unwrap_or_default()).ok_or(Uncheckable::Method)
    };
    let (hash, salt) = (decoded(&protection.hash)?, decoded(&protection.salt)?);
    let algorithm = protection.algorithm.as_deref().and_then(HashAlg::from_name);
    let algorithm = algorithm.ok_or(Uncheckable::Method)?;
    let rounds = protection.spin_count.unwrap_or(0);
    if rounds > MAX_PROTECTION_ROUNDS {
        return Err(Uncheckable::Rounds);
    }
    if password.is_empty() {
        return Ok(false);
    }
    /* Word's way, then the letter of the standard, which hashes what was
    typed: programs that follow it write such files. */
    let mut texts = [words_text(password), password.to_owned()].into_iter();
    Ok(texts.any(|text| algorithm.spun(&salt, &text, rounds, false) == hash))
}

/// `edit`, enforced; with a password it takes the password to end it.
pub fn new_protection(
    edit: ProtectionEdit,
    password: Option<&str>,
) -> Result<DocumentProtection, DocxError> {
    let open = DocumentProtection {
        edit: Some(edit),
        enforcement: true,
        ..DocumentProtection::default()
    };
    let Some(password) = password.filter(|p| !p.is_empty()) else {
        return Ok(open);
    };
    let mut salt = [0; SALT];
    getrandom::fill(&mut salt).map_err(|_| DocxError::NoRandomNumbers)?;
    Ok(sealed(open, &words_text(password), &salt, ROUNDS))
}

/// Issue #1328 — `open`, ended by the password of which an old file has only
/// `old`, its 32 bits (`lKeyProtDoc`, [MS-DOC] 2.7.2). That is what Word hashes
/// for a `.docx` as well, so the password opens this one too, though nobody here
/// knows it.
pub fn with_old_password(
    open: DocumentProtection,
    old: u32,
) -> Result<DocumentProtection, DocxError> {
    let mut salt = [0; SALT];
    getrandom::fill(&mut salt).map_err(|_| DocxError::NoRandomNumbers)?;
    Ok(sealed(open, &old_text(old), &salt, ROUNDS))
}

/// `open` with the hash of `text`.
fn sealed(open: DocumentProtection, text: &str, salt: &[u8], rounds: u32) -> DocumentProtection {
    let hash = HashAlg::Sha512.spun(salt, text, rounds, false);
    DocumentProtection {
        hash: Some(engine::base64::encode(&hash)),
        salt: Some(engine::base64::encode(salt)),
        spin_count: Some(rounds),
        algorithm: Some("SHA-512".into()),
        ..open
    }
}

/// What Word hashes in place of what was typed.
fn words_text(password: &str) -> String {
    let bytes = low_bytes(password);
    xor_key(&bytes).map_or_else(String::new, |key| old_text(verifier(key, &bytes)))
}

/// The 32 bits of a password as text: the bytes a `.doc` holds, in their order.
fn old_text(old: u32) -> String {
    let bytes = old.to_le_bytes();
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDIT: ProtectionEdit = ProtectionEdit::Forms;

    fn hashed(text: &str) -> DocumentProtection {
        let open = new_protection(EDIT, None).expect("nothing to make");
        sealed(open, text, &[7; SALT], 5)
    }

    /// The example of the standard (Part 4, the legacy hash).
    #[test]
    fn the_old_hash_is_the_standards() {
        assert_eq!(words_text("Example"), "7EEDCE64");
        assert_eq!(words_text(""), "");
        /* The first 15 characters count, also of Arabic. */
        let long = "0123456789abcdefgh";
        assert_eq!(words_text(long), words_text(&long[..15]));
        assert_ne!(words_text("سر"), words_text("رس"));
    }

    /// Python's `hashlib` over the same bytes says so too, for the hash of
    /// today and the one of 2007.
    #[test]
    fn the_hash_is_the_one_a_file_has() {
        let salt: Vec<u8> = (0..16).collect();
        let sums = [
            (
                HashAlg::Sha512,
                "1pwJlGR5u8GDl1ByjW+XJIpr+z7m6G/s41Sc+gviVQdhFER8IECnvo5+/hMRUSdlftUM1cRKlxhjsKwNDaa5Yw==",
            ),
            (HashAlg::Sha1, "VANNzMrIksS5HyzsyPzk3m+OOTs="),
        ];
        for (algorithm, sum) in sums {
            let hash = algorithm.spun(&salt, &words_text("Example"), 10, false);
            assert_eq!(engine::base64::encode(&hash), sum);
        }
    }

    /// What Word 2010 wrote for the password "Example": the hash and the salt
    /// of `bug56076.docx`, a test file of Apache POI (Apache-2.0).
    #[test]
    fn a_protection_word_wrote_opens_with_its_password() {
        let word = DocumentProtection {
            algorithm: Some("SHA-1".into()),
            spin_count: Some(100_000),
            hash: Some("MUHbcmpC9AnlLsd9v3lW0j30y6E=".into()),
            salt: Some("2Z+i7o/0EZyUNakVeWzU/w==".into()),
            ..hashed("x")
        };
        assert_eq!(opens_protection(&word, "Example"), Ok(true));
        assert_eq!(opens_protection(&word, "example"), Ok(false));
    }

    /// Issue #1328. The bytes are the ones a letter to Bugtraq of July 14, 2005
    /// gives for a file of Word 2003: its XML says
    /// `unprotectPassword="1FC6CBEB"`, its `.doc` has them the other way round.
    #[test]
    fn the_password_of_an_old_file_opens_the_new_one() {
        let in_the_doc = u32::from_le_bytes([0xEB, 0xCB, 0xC6, 0x1F]);
        assert_eq!(in_the_doc, 0x1FC6_CBEB);
        assert_eq!(old_text(in_the_doc), words_text("test"));
        let open = new_protection(EDIT, None).expect("nothing to make");
        let carried = with_old_password(open, in_the_doc).expect("made");
        assert_eq!(carried.enforced_mode(), Some(EDIT));
        assert_eq!(opens_protection(&carried, "test"), Ok(true));
        assert_ne!(old_text(in_the_doc), words_text("Test"));
    }

    #[test]
    fn a_protection_opens_with_its_password_alone() {
        let locked = hashed(&words_text("open sesame"));
        assert_eq!(opens_protection(&locked, "open sesame"), Ok(true));
        for wrong in ["", "Open sesame", "open sesam", "open sesame "] {
            assert_eq!(opens_protection(&locked, wrong), Ok(false), "{wrong:?}");
        }
        /* A program that takes the standard at its word hashes what was
        typed. */
        let plain = hashed("open sesame");
        assert_eq!(opens_protection(&plain, "open sesame"), Ok(true));
        assert_eq!(opens_protection(&plain, "Open sesame"), Ok(false));
    }

    #[test]
    fn a_new_protection_is_made_as_word_makes_it() {
        let new = new_protection(EDIT, Some("open sesame")).expect("made");
        assert_eq!(new.enforced_mode(), Some(EDIT));
        assert_eq!(new.spin_count, Some(100_000));
        assert_eq!(new.algorithm.as_deref(), Some("SHA-512"));
        assert_eq!(opens_protection(&new, "open sesame"), Ok(true));
        let salt = engine::base64::decode(&new.salt.unwrap()).expect("base64");
        assert!(salt.len() == SALT && salt != [0; SALT]);
        for none in [None, Some("")] {
            let open = new_protection(EDIT, none).expect("made");
            assert!(open.enforcement && !open.has_password());
        }
    }

    #[test]
    fn a_file_cannot_ask_for_any_number_of_rounds() {
        let file = |rounds| DocumentProtection {
            spin_count: Some(rounds),
            ..hashed("x")
        };
        for rounds in [MAX_PROTECTION_ROUNDS + 1, u32::MAX] {
            assert_eq!(
                opens_protection(&file(rounds), "x"),
                Err(Uncheckable::Rounds)
            );
        }
        assert_eq!(opens_protection(&file(3), "x"), Ok(false));
    }

    #[test]
    fn what_cannot_be_checked_is_said() {
        for (algorithm, hash) in [("MD5", "AAAA"), ("sid:99", "AAAA"), ("SHA-1", "no base64!")] {
            let file = DocumentProtection {
                algorithm: Some(algorithm.into()),
                hash: Some(hash.into()),
                ..hashed("x")
            };
            assert_eq!(opens_protection(&file, "x"), Err(Uncheckable::Method));
        }
    }
}
