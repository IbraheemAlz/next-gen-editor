//! Issue #582 — a document with a password to open ([MS-DOC] 2.2.6): the
//! person who has the password gets its streams as they were.
//!
//! `FibBase` is readable in every file and says which of three schemes the
//! writer used ([MS-OFFCRYPTO] 2.3.5 - 2.3.7):
//!
//! - **RC4** (Word 97 / 2000, LibreOffice) and **RC4 CryptoAPI** (Word 2002 and
//!   later): the first `lKey` bytes of the table stream are the encryption
//!   header. Every 512 bytes of a stream have a key of their own, made of the
//!   password, the header's salt and their number.
//! - **XOR obfuscation**: the streams are mixed with 16 bytes made of the
//!   password; `lKey` says whether it is the right one ([`xor`]).
//!
//! The password is compared with the file's own verifier BEFORE anything is
//! decrypted: a wrong one is [`DocError::WrongPassword`], never garbage. A
//! header that [MS-DOC] does not know is [`DocError::UnsupportedEncryption`].
//!
//! Read only: what is opened here is saved as a `.docx`, with the same password
//! and today's encryption (`format_docx::encrypt_package`, issue #445).

mod rc4;
#[cfg(test)]
mod tests;
pub(crate) mod xor;

use format_docx::opc::offcrypto::HashAlg;

use crate::Streams;
use crate::error::{DocError, malformed};
use crate::fib::Base;
use crate::le::{u16_at, u32_at};

/// The structure an error names, in the table stream.
const PART: &str = "Table: EncryptionHeader";
/// So much of the `WordDocument` stream is never encrypted (2.2.6.1 - 3).
pub(crate) const READABLE_HEAD: usize = 68;
/// The bytes of a stream that share one RC4 key.
const BLOCK: usize = 512;
/// The longest password Word 97-2003 takes, in UTF-16 units. LibreOffice cuts
/// a longer one there without a word, so whoever typed it gets in with it.
const OLD_LIMIT: usize = 15;

/// What turns the bytes of a stream back, and there again.
pub(crate) enum Cipher {
    Rc4(Keys),
    Xor([u8; 16]),
}

/// Put `streams` in the clear when `password` is the document's; else they stay
/// as they are.
pub(crate) fn decrypt(base: &Base, password: &str, streams: &mut Streams) -> Result<(), DocError> {
    let (cipher, header) = if base.obfuscated {
        (xor::unlock(base.l_key, password).map(Cipher::Xor), 0)
    } else {
        let len = base.l_key as usize;
        let header = streams
            .table
            .get(..len)
            .ok_or_else(|| malformed(PART, format!("{len} bytes, past the stream's end")))?;
        (unlock(header, password)?.map(Cipher::Rc4), len)
    };
    let cipher = cipher.ok_or(DocError::WrongPassword)?;
    cipher.apply(&mut streams.word, READABLE_HEAD);
    cipher.apply(&mut streams.table, header);
    cipher.apply(&mut streams.data, 0);
    Ok(())
}

impl Cipher {
    /// Turn `stream` behind its first `readable` bytes, which count all the
    /// same: what a byte is mixed with goes by its place in the stream.
    pub(crate) fn apply(&self, stream: &mut [u8], readable: usize) {
        match self {
            Cipher::Xor(mix) => xor::turn(stream, readable, mix),
            Cipher::Rc4(keys) => {
                for (n, block) in stream.chunks_mut(BLOCK).enumerate() {
                    let from = readable.saturating_sub(n * BLOCK);
                    rc4::turn(block, from, &keys.key(n as u32));
                }
            }
        }
    }
}

/// The RC4 keys of one document.
pub(crate) struct Keys {
    /// What the password and the salt come to.
    hash: Vec<u8>,
    /// The bytes of a CryptoAPI key; `None` = the older scheme.
    len: Option<usize>,
}

impl Keys {
    /// `password` is UTF-16LE.
    pub(crate) fn new(salt: &[u8], password: &[u8], len: Option<usize>) -> Keys {
        let hash = match len {
            Some(_) => HashAlg::Sha1.digest(&[salt, password]),
            None => {
                let round = [&rc4::md5(password)[..5], salt].concat();
                rc4::md5(&round.repeat(16))[..5].to_vec()
            }
        };
        Keys { hash, len }
    }

    /// The key of the 512 bytes with the number `n` (2.3.5.2, 2.3.6.2).
    fn key(&self, n: u32) -> Vec<u8> {
        let mut key = self.digest(&[&self.hash[..], &n.to_le_bytes()].concat());
        key.truncate(self.len.unwrap_or(16));
        /* 40 bits are written as 128, the rest of them zero. */
        if key.len() == 5 {
            key.resize(16, 0);
        }
        key
    }

    /// The hash of the scheme.
    pub(crate) fn digest(&self, bytes: &[u8]) -> Vec<u8> {
        match self.len {
            Some(_) => HashAlg::Sha1.digest(&[bytes]),
            None => rc4::md5(bytes).to_vec(),
        }
    }

    /// Turn a verifier and its hash, which stand behind each other for the
    /// cipher.
    pub(crate) fn turn_verifier(&self, both: &mut [u8]) {
        rc4::turn(both, 0, &self.key(0));
    }
}

/// The keys of a document with the encryption header `header`, or `None` when
/// `password` is not the one it was made with.
fn unlock(header: &[u8], password: &str) -> Result<Option<Keys>, DocError> {
    let unsupported = |what: String| Err(DocError::UnsupportedEncryption(what));
    /* EncryptionVersionInfo: the major, then the minor version. */
    let check = match (u16_at(header, 0), u16_at(header, 2)) {
        (Some(1), Some(1)) => Check::rc4(header),
        (Some(2..=4), Some(2)) => Check::crypto_api(header)?,
        (Some(3 | 4), Some(3)) => return unsupported("extensible encryption".into()),
        (Some(major), Some(minor)) => return unsupported(format!("version {major}.{minor}")),
        _ => None,
    };
    let check = check.ok_or_else(|| malformed(PART, "the header is cut short"))?;
    let typed: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let short = &typed[..typed.len().min(2 * OLD_LIMIT)];
    let keys = [&typed, short].map(|password| Keys::new(check.salt, password, check.key_len));
    Ok(keys.into_iter().find(|keys| check.opens(keys)))
}

/// What the header has to tell a right password from a wrong one: random bytes
/// and their hash, encrypted with the key of block 0.
struct Check<'a> {
    salt: &'a [u8],
    verifier: &'a [u8],
    verifier_hash: &'a [u8],
    /// As in [`Keys`].
    key_len: Option<usize>,
}

impl<'a> Check<'a> {
    /// 2.3.6.1: version, salt, verifier, hash.
    fn rc4(header: &'a [u8]) -> Option<Check<'a>> {
        Some(Check {
            salt: header.get(4..20)?,
            verifier: header.get(20..36)?,
            verifier_hash: header.get(36..52)?,
            key_len: None,
        })
    }

    /// 2.3.5.1: version, flags, the size of the `EncryptionHeader` (2.3.2) and
    /// that, then the `EncryptionVerifier` (2.3.3). `None` = cut short.
    fn crypto_api(header: &'a [u8]) -> Result<Option<Check<'a>>, DocError> {
        const F_EXTERNAL: u32 = 0x10;
        const F_AES: u32 = 0x20;
        const RC4: u32 = 0x6801;
        const SHA1: u32 = 0x8004;
        let field = |i: usize| u32_at(header, 12 + 4 * i);
        let (Some(flags), Some(alg), Some(hash), Some(bits)) =
            (field(0), field(2), field(3), field(4))
        else {
            return Ok(None);
        };
        let unsupported = |what: String| Err(DocError::UnsupportedEncryption(what));
        if flags & F_EXTERNAL != 0 {
            return unsupported("a key provider of its own".into());
        }
        /* 0 = what the flags say, which without `fAES` is RC4 and SHA-1. */
        if flags & F_AES != 0 || !matches!(alg, 0 | RC4) || !matches!(hash, 0 | SHA1) {
            return unsupported(format!("algorithm 0x{alg:X} with hash 0x{hash:X}"));
        }
        let bits = if bits == 0 { 40 } else { bits };
        if !(40..=128).contains(&bits) || bits % 8 != 0 {
            return unsupported(format!("RC4 with a key of {bits} bits"));
        }
        let size = u32_at(header, 8).map_or(usize::MAX, |size| size as usize);
        let verifier = size.checked_add(12).and_then(|at| header.get(at..));
        Ok(verifier.and_then(|verifier| {
            Some(Check {
                salt: verifier.get(4..20)?,
                verifier: verifier.get(20..36)?,
                verifier_hash: verifier.get(40..60)?,
                key_len: Some(bits as usize / 8),
            })
        }))
    }

    fn opens(&self, keys: &Keys) -> bool {
        let mut both = [self.verifier, self.verifier_hash].concat();
        keys.turn_verifier(&mut both);
        let (verifier, hash) = both.split_at(self.verifier.len());
        keys.digest(verifier) == hash
    }
}
