//! A password to open for the test writer ([MS-DOC] 2.2.6), as Word stores one.

use crate::crypt::{Cipher, Keys, READABLE_HEAD, xor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Xor,
    Rc4,
    /// RC4 CryptoAPI with a key of so many bits.
    CryptoApi(u32),
}

#[derive(Debug, Clone)]
pub struct Protection {
    pub scheme: Scheme,
    pub password: String,
}

/// The parts of a protected file that are not text.
pub(super) struct Sealed {
    pub(super) cipher: Cipher,
    /// The start of the table stream.
    pub(super) header: Vec<u8>,
    pub(super) l_key: u32,
    /// `fEncrypted`, and `fObfuscated` with it.
    pub(super) flags: u16,
}

/// The same bytes every time: a test names what it expects.
const SALT: [u8; 16] = *b"salt of the test";
const VERIFIER: [u8; 16] = *b"0123456789abcdef";

impl Protection {
    pub fn new(scheme: Scheme, password: &str) -> Protection {
        Protection {
            scheme,
            password: password.to_string(),
        }
    }

    pub(super) fn seal(&self) -> Sealed {
        let password: Vec<u8> = self
            .password
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let key_len = match self.scheme {
            Scheme::Xor => return self.obfuscate(),
            Scheme::Rc4 => None,
            Scheme::CryptoApi(bits) => Some(bits as usize / 8),
        };
        let keys = Keys::new(&SALT, &password, key_len);
        let mut both = [&VERIFIER[..], &keys.digest(&VERIFIER)].concat();
        keys.turn_verifier(&mut both);
        let (verifier, hash) = both.split_at(VERIFIER.len());
        let header = match self.scheme {
            Scheme::CryptoApi(bits) => {
                let words = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect();
                let provider: Vec<u8> = "Microsoft Enhanced Cryptographic Provider v1.0\0"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                let size = 32 + provider.len() as u32;
                let start: Vec<u8> = words(&[
                    0x0002_0004,
                    0xC,
                    size,
                    0xC,
                    0,
                    0x6801,
                    0x8004,
                    bits,
                    1,
                    0,
                    0,
                ]);
                let (salt_size, hash_size): (Vec<u8>, Vec<u8>) = (words(&[16]), words(&[20]));
                [
                    &start,
                    &provider,
                    &salt_size,
                    &SALT[..],
                    verifier,
                    &hash_size,
                    hash,
                ]
                .concat()
            }
            _ => [&[1, 0, 1, 0], &SALT[..], verifier, hash].concat(),
        };
        Sealed {
            cipher: Cipher::Rc4(keys),
            l_key: header.len() as u32,
            header,
            flags: 0x0100,
        }
    }

    fn obfuscate(&self) -> Sealed {
        let password: Vec<u8> = self.password.bytes().collect();
        let key = xor::key(&password).expect("1 to 15 characters");
        Sealed {
            cipher: Cipher::Xor(xor::mix(key, &password)),
            header: Vec::new(),
            l_key: xor::verifier(key, &password),
            flags: 0x8100,
        }
    }
}

impl Sealed {
    pub(super) fn turn(&self, word: &mut [u8], table: &mut [u8]) {
        self.cipher.apply(word, READABLE_HEAD);
        self.cipher.apply(table, self.header.len());
    }
}
