//! Issue #345 — reading an encrypted (password-protected) package:
//! MS-OFFCRYPTO / ECMA-376 Part 2 "Encryption".
//!
//! An encrypted `.docx` is an OLE compound file ([`super::cfb`]) whose
//! `EncryptionInfo` stream says how the key is derived from the password
//! and whose `EncryptedPackage` stream holds the encrypted ZIP. Two
//! schemes are read:
//!
//! - **Agile** (version 4.4 — every Office since 2010): an XML descriptor;
//!   the password key is `H(salt ‖ UTF-16LE(password))` re-hashed
//!   `spinCount` times as `H(LE32(i) ‖ h)`, then `H(h ‖ blockKey)` per
//!   purpose (verifier input, verifier hash, the wrapped key), truncated
//!   (or `0x36`-padded) to the key size. The password is verified by
//!   decrypting the verifier input and comparing its hash; the wrapped
//!   intermediate key then decrypts the package in 4096-byte segments,
//!   each AES-CBC with IV `H(keyDataSalt ‖ LE32(segment))`. Hashes
//!   SHA-1 / SHA-256 / SHA-384 / SHA-512, AES-128/192/256.
//! - **Standard** (versions 3.2 / 4.2 with the AES flag — Office 2007):
//!   SHA-1, a fixed 50 000 spins, the CryptoAPI key derivation, AES-ECB.
//!
//! RC4 ("CryptoAPI" / binary-format) and extensible encryption are
//! refused as unsupported.
//!
//! An agile file carries an HMAC of the encrypted package
//! (`dataIntegrity`, §2.3.4.14). It is checked once the password is known
//! to be right and before anything is decrypted: a file that was damaged
//! or changed is [`DocxError::IntegrityFailed`] (issue #445). The schema
//! lets a producer other than Office leave it out; such a file opens.
//!
//! The way back, a document saved with its password, is [`super::encrypt`].
//!
//! Hostile input: the spin count is capped at MS-OFFCRYPTO's own maximum
//! (10 000 000), the declared package size is bounded by the caller's
//! package budget, and every length is checked before slicing.

use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray};
use quick_xml::events::Event as XmlEvent;
use quick_xml::reader::Reader;
use sha1::Digest;

use super::cfb::CompoundFile;
use crate::error::DocxError;

/// MS-OFFCRYPTO §2.3.4.11: "spinCount … MUST NOT be greater than
/// 10,000,000".
pub const MAX_SPIN_COUNT: u32 = 10_000_000;
/// MS-OFFCRYPTO §2.3.4.10, `ST_BlockSize`: an even number from 2 to 4096.
const MAX_BLOCK_SIZE: usize = 4096;
/// The longest key AES has, in bytes.
const MAX_KEY_LEN: usize = 32;
/// Agile package segment size.
pub(super) const SEGMENT: usize = 4096;
/// Agile block keys: of the password key encryptor (MS-OFFCRYPTO §2.3.4.13)
/// and of the data integrity (§2.3.4.14).
pub(super) const BLOCK_VERIFIER_INPUT: [u8; 8] = [0xfe, 0xa7, 0xd2, 0x76, 0x3b, 0x4b, 0x9e, 0x79];
pub(super) const BLOCK_VERIFIER_HASH: [u8; 8] = [0xd7, 0xaa, 0x0f, 0x6d, 0x30, 0x61, 0x34, 0x4e];
pub(super) const BLOCK_KEY: [u8; 8] = [0x14, 0x6e, 0x0b, 0xe7, 0xab, 0xac, 0xd0, 0xd6];
pub(super) const BLOCK_HMAC_KEY: [u8; 8] = [0x5f, 0xb2, 0xad, 0x01, 0x0c, 0xb9, 0xe1, 0xf6];
pub(super) const BLOCK_HMAC_VALUE: [u8; 8] = [0xa0, 0x67, 0x7f, 0x02, 0xb2, 0x2c, 0x84, 0x33];

/// The hash algorithms the agile descriptor may name (MD5 / RIPEMD and
/// the like are refused as unsupported).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlg {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl HashAlg {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_uppercase().replace('-', "").as_str() {
            "SHA1" => Self::Sha1,
            "SHA256" => Self::Sha256,
            "SHA384" => Self::Sha384,
            "SHA512" => Self::Sha512,
            _ => return None,
        })
    }

    /// The name an agile descriptor gives it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Sha1 => "SHA1",
            Self::Sha256 => "SHA256",
            Self::Sha384 => "SHA384",
            Self::Sha512 => "SHA512",
        }
    }

    /// The bytes of one hash.
    pub(super) fn size(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    /// `H(parts[0] ‖ parts[1] ‖ …)`.
    pub fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        fn run<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut d = D::new();
            for p in parts {
                d.update(p);
            }
            d.finalize().to_vec()
        }
        match self {
            Self::Sha1 => run::<sha1::Sha1>(parts),
            Self::Sha256 => run::<sha2::Sha256>(parts),
            Self::Sha384 => run::<sha2::Sha384>(parts),
            Self::Sha512 => run::<sha2::Sha512>(parts),
        }
    }

    /// The HMAC of `message` (RFC 2104).
    pub(super) fn hmac(self, key: &[u8], message: &[u8]) -> Vec<u8> {
        let block = match self {
            Self::Sha1 | Self::Sha256 => 64,
            Self::Sha384 | Self::Sha512 => 128,
        };
        let key = match key.len() > block {
            true => self.digest(&[key]),
            false => key.to_vec(),
        };
        let key = fit(key, block, 0);
        let xored = |pad: u8| key.iter().map(|b| b ^ pad).collect::<Vec<u8>>();
        let inner = self.digest(&[&xored(0x36), message]);
        self.digest(&[&xored(0x5c), &inner])
    }

    /// The key a password gives for one purpose: `H(h ‖ block)` as `len`
    /// bytes (§2.3.4.11), `h` being [`Self::password_hash`].
    pub(super) fn block_key(self, h: &[u8], block: &[u8], len: usize) -> Vec<u8> {
        fit(self.digest(&[h, block]), len, 0x36)
    }

    /// The initialization vector `H(salt ‖ block)` as `len` bytes (§2.3.4.12).
    pub(super) fn block_iv(self, salt: &[u8], block: &[u8], len: usize) -> Vec<u8> {
        fit(self.digest(&[salt, block]), len, 0x36)
    }

    /// The iterated password hash: `H0 = H(salt ‖ UTF-16LE(password))`,
    /// `Hn = H(LE32(n - 1) ‖ Hn-1)` for `spin` rounds.
    pub fn password_hash(self, salt: &[u8], password: &str, spin: u32) -> Vec<u8> {
        self.spun(salt, password, spin, true)
    }

    /// [`Self::password_hash`]; the number of a round stands in front of the
    /// hash (`number_first`) or behind it.
    pub(super) fn spun(
        self,
        salt: &[u8],
        password: &str,
        spin: u32,
        number_first: bool,
    ) -> Vec<u8> {
        fn run<D: Digest>(salt: &[u8], pw: &[u8], spin: u32, number_first: bool) -> Vec<u8> {
            let mut h = D::new().chain_update(salt).chain_update(pw).finalize();
            for i in 0..spin {
                let number = i.to_le_bytes();
                let round = match number_first {
                    true => D::new().chain_update(number).chain_update(&h),
                    false => D::new().chain_update(&h).chain_update(number),
                };
                h = round.finalize();
            }
            h.to_vec()
        }
        let pw: Vec<u8> = password
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        match self {
            Self::Sha1 => run::<sha1::Sha1>(salt, &pw, spin, number_first),
            Self::Sha256 => run::<sha2::Sha256>(salt, &pw, spin, number_first),
            Self::Sha384 => run::<sha2::Sha384>(salt, &pw, spin, number_first),
            Self::Sha512 => run::<sha2::Sha512>(salt, &pw, spin, number_first),
        }
    }
}

/// An AES key of any of the three sizes.
pub(super) enum AesKey {
    K128(aes::Aes128),
    K192(aes::Aes192),
    K256(aes::Aes256),
}

impl AesKey {
    pub(super) fn new(key: &[u8]) -> Result<Self, DocxError> {
        let bad = || DocxError::UnsupportedEncryption(format!("{}-bit AES key", key.len() * 8));
        Ok(match key.len() {
            16 => Self::K128(aes::Aes128::new_from_slice(key).map_err(|_| bad())?),
            24 => Self::K192(aes::Aes192::new_from_slice(key).map_err(|_| bad())?),
            32 => Self::K256(aes::Aes256::new_from_slice(key).map_err(|_| bad())?),
            _ => return Err(bad()),
        })
    }

    fn decrypt_block(&self, block: &mut [u8]) {
        let b = GenericArray::from_mut_slice(block);
        match self {
            Self::K128(k) => k.decrypt_block(b),
            Self::K192(k) => k.decrypt_block(b),
            Self::K256(k) => k.decrypt_block(b),
        }
    }

    fn encrypt_block(&self, block: &mut [u8]) {
        let b = GenericArray::from_mut_slice(block);
        match self {
            Self::K128(k) => k.encrypt_block(b),
            Self::K192(k) => k.encrypt_block(b),
            Self::K256(k) => k.encrypt_block(b),
        }
    }

    /// AES-CBC encryption of `data`, whole blocks of 16 bytes, in place.
    pub(super) fn cbc_encrypt(&self, iv: &[u8], data: &mut [u8]) {
        debug_assert!(iv.len() == 16 && data.len() % 16 == 0);
        let mut prev = [0u8; 16];
        prev.copy_from_slice(iv);
        for block in data.chunks_exact_mut(16) {
            for (b, p) in block.iter_mut().zip(prev) {
                *b ^= p;
            }
            self.encrypt_block(block);
            prev.copy_from_slice(block);
        }
    }

    /// AES-CBC decryption of the whole 16-byte blocks of `data` (a
    /// trailing partial block is dropped).
    fn cbc_decrypt(&self, iv: &[u8], data: &[u8]) -> Vec<u8> {
        let mut prev = [0u8; 16];
        let n = iv.len().min(16);
        prev[..n].copy_from_slice(&iv[..n]);
        let mut out = Vec::with_capacity(data.len() / 16 * 16);
        for chunk in data.chunks_exact(16) {
            let mut block = [0u8; 16];
            block.copy_from_slice(chunk);
            self.decrypt_block(&mut block);
            for (b, p) in block.iter_mut().zip(prev) {
                *b ^= p;
            }
            out.extend_from_slice(&block);
            prev.copy_from_slice(chunk);
        }
        out
    }

    /// AES-ECB decryption of the whole 16-byte blocks of `data`.
    fn ecb_decrypt(&self, data: &[u8]) -> Vec<u8> {
        let mut out = data[..data.len() / 16 * 16].to_vec();
        for block in out.chunks_exact_mut(16) {
            self.decrypt_block(block);
        }
        out
    }
}

/// Standard base64 (RFC 4648) with whitespace ignored; `None` on any other
/// character outside the alphabet. Issue #579 — the engine's codec is the
/// ONE implementation.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    engine::base64::decode(s)
}

/// `buf` truncated to `len` bytes, or right-padded with `pad` to it.
fn fit(mut buf: Vec<u8>, len: usize, pad: u8) -> Vec<u8> {
    buf.resize(len, pad);
    buf
}

fn malformed(what: &str) -> DocxError {
    DocxError::UnsupportedEncryption(format!("malformed encryption descriptor ({what})"))
}

/// The agile descriptor's `<keyData>` (the package key) and the password
/// `<p:encryptedKey>`.
#[derive(Debug, Default)]
struct AgileDescriptor {
    key_salt: Vec<u8>,
    key_block_size: usize,
    key_bits: usize,
    key_hash: Option<HashAlg>,
    key_cipher_ok: bool,
    pw_spin: u32,
    pw_salt: Vec<u8>,
    pw_block_size: usize,
    pw_key_bits: usize,
    pw_hash: Option<HashAlg>,
    pw_cipher_ok: bool,
    verifier_input: Vec<u8>,
    verifier_hash: Vec<u8>,
    encrypted_key: Vec<u8>,
    has_password_encryptor: bool,
    /// `<dataIntegrity>`: the encrypted key and value of the HMAC.
    integrity: Option<(Vec<u8>, Vec<u8>)>,
}

fn parse_agile(xml: &[u8]) -> Result<AgileDescriptor, DocxError> {
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut d = AgileDescriptor::default();
    loop {
        let evt = reader
            .read_event_into(&mut buf)
            .map_err(|_| malformed("XML"))?;
        let e = match &evt {
            XmlEvent::Start(e) | XmlEvent::Empty(e) => e,
            XmlEvent::Eof => break,
            _ => {
                buf.clear();
                continue;
            }
        };
        let local = e.local_name();
        let local = local.as_ref();
        if local == b"dataIntegrity" {
            let value = |name: &str| -> Result<Vec<u8>, DocxError> {
                let found = e.try_get_attribute(name).ok().flatten();
                let text = found.and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()));
                text.and_then(|t| base64_decode(t.trim()))
                    .ok_or_else(|| malformed("dataIntegrity"))
            };
            d.integrity = Some((value("encryptedHmacKey")?, value("encryptedHmacValue")?));
        } else if local == b"keyData" || local == b"encryptedKey" {
            let is_key = local == b"keyData";
            if !is_key {
                d.has_password_encryptor = true;
            }
            for a in e.attributes().flatten() {
                let Ok(v) = a.unescape_value() else { continue };
                let v = v.trim();
                let num = || v.parse::<usize>().map_err(|_| malformed("number"));
                let b64 = || base64_decode(v).ok_or_else(|| malformed("base64"));
                match (is_key, a.key.local_name().as_ref()) {
                    (true, b"saltValue") => d.key_salt = b64()?,
                    (true, b"blockSize") => d.key_block_size = num()?,
                    (true, b"keyBits") => d.key_bits = num()?,
                    (true, b"hashAlgorithm") => d.key_hash = HashAlg::from_name(v),
                    (true, b"cipherAlgorithm") => d.key_cipher_ok = v == "AES",
                    (false, b"spinCount") => {
                        d.pw_spin = v.parse().map_err(|_| malformed("spinCount"))?
                    }
                    (false, b"saltValue") => d.pw_salt = b64()?,
                    (false, b"blockSize") => d.pw_block_size = num()?,
                    (false, b"keyBits") => d.pw_key_bits = num()?,
                    (false, b"hashAlgorithm") => d.pw_hash = HashAlg::from_name(v),
                    (false, b"cipherAlgorithm") => d.pw_cipher_ok = v == "AES",
                    (false, b"encryptedVerifierHashInput") => d.verifier_input = b64()?,
                    (false, b"encryptedVerifierHashValue") => d.verifier_hash = b64()?,
                    (false, b"encryptedKeyValue") => d.encrypted_key = b64()?,
                    _ => {}
                }
            }
        }
        buf.clear();
    }
    Ok(d)
}

/// The agile scheme: verify `password`, unwrap the package key, decrypt.
fn decrypt_agile(
    info: &[u8],
    package: &[u8],
    password: &str,
    max_len: u64,
) -> Result<Vec<u8>, DocxError> {
    let xml = info.get(8..).ok_or_else(|| malformed("truncated"))?;
    let d = parse_agile(xml)?;
    if !d.has_password_encryptor {
        return Err(DocxError::UnsupportedEncryption(
            "no password key encryptor (certificate encryption)".into(),
        ));
    }
    let (Some(key_hash), Some(pw_hash)) = (d.key_hash, d.pw_hash) else {
        return Err(DocxError::UnsupportedEncryption(
            "hash algorithm other than SHA-1 / SHA-2".into(),
        ));
    };
    if !(d.key_cipher_ok && d.pw_cipher_ok) {
        return Err(DocxError::UnsupportedEncryption(
            "cipher other than AES".into(),
        ));
    }
    if d.pw_spin > MAX_SPIN_COUNT {
        return Err(malformed("spinCount above 10,000,000"));
    }
    let (key_len, pw_key_len) = (d.key_bits / 8, d.pw_key_bits / 8);
    /* Issue #1407 — these are the file's own numbers, and each becomes the
    length of a buffer: a size of 4 GB took the engine down on opening. */
    let is_block = |size: usize| (1..=MAX_BLOCK_SIZE).contains(&size);
    if !is_block(d.pw_block_size) || !is_block(d.key_block_size) || d.pw_salt.is_empty() {
        return Err(malformed("block size / salt"));
    }
    if pw_key_len > MAX_KEY_LEN {
        return Err(malformed("keyBits"));
    }
    let h = pw_hash.password_hash(&d.pw_salt, password, d.pw_spin);
    let derive = |block: &[u8]| pw_hash.block_key(&h, block, pw_key_len);
    let iv = fit(d.pw_salt.clone(), d.pw_block_size, 0);

    let verifier_input =
        AesKey::new(&derive(&BLOCK_VERIFIER_INPUT))?.cbc_decrypt(&iv, &d.verifier_input);
    let verifier_hash =
        AesKey::new(&derive(&BLOCK_VERIFIER_HASH))?.cbc_decrypt(&iv, &d.verifier_hash);
    let salt_len = d.pw_salt.len().min(verifier_input.len());
    let expected = pw_hash.digest(&[&verifier_input[..salt_len]]);
    if verifier_hash.get(..expected.len()) != Some(expected.as_slice()) {
        return Err(DocxError::WrongPassword);
    }
    let secret = AesKey::new(&derive(&BLOCK_KEY))?.cbc_decrypt(&iv, &d.encrypted_key);
    let secret = secret
        .get(..key_len)
        .ok_or_else(|| malformed("wrapped key"))?;
    let key = AesKey::new(secret)?;
    if let Some((hmac_key, hmac_value)) = &d.integrity {
        /* The random key has the size of a hash: §2.3.4.14 says of the salt,
        but Office's files, the one in §3.11 included, hold a hash's worth. */
        let decrypted = |block: &[u8], data: &[u8]| {
            let iv = key_hash.block_iv(&d.key_salt, block, d.key_block_size);
            let mut plain = key.cbc_decrypt(&iv, data);
            plain.truncate(key_hash.size());
            plain
        };
        let hmac_key = decrypted(&BLOCK_HMAC_KEY, hmac_key);
        let expected = decrypted(&BLOCK_HMAC_VALUE, hmac_value);
        if key_hash.hmac(&hmac_key, package) != expected {
            return Err(DocxError::IntegrityFailed);
        }
    }

    let (size, data) = package_size(package, max_len)?;
    let mut out = Vec::with_capacity(data.len().min(size + SEGMENT));
    for (i, seg) in data.chunks(SEGMENT).enumerate() {
        if out.len() >= size {
            break;
        }
        let seg_iv = key_hash.block_iv(&d.key_salt, &(i as u32).to_le_bytes(), d.key_block_size);
        out.extend_from_slice(&key.cbc_decrypt(&seg_iv, seg));
    }
    finish_package(out, size)
}

/// The standard (Office 2007) scheme: SHA-1, 50 000 spins, AES-ECB.
fn decrypt_standard(
    info: &[u8],
    package: &[u8],
    password: &str,
    max_len: u64,
) -> Result<Vec<u8>, DocxError> {
    let u32_at = |at: usize| -> Result<u32, DocxError> {
        info.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| malformed("truncated header"))
    };
    let flags = u32_at(4)?;
    const F_CRYPTOAPI: u32 = 0x04;
    const F_AES: u32 = 0x20;
    if flags & F_CRYPTOAPI == 0 || flags & F_AES == 0 {
        return Err(DocxError::UnsupportedEncryption(
            "RC4 (CryptoAPI) encryption".into(),
        ));
    }
    let header_size = u32_at(8)? as usize;
    let header = 12;
    let alg_id = u32_at(header + 8)?;
    let alg_hash = u32_at(header + 12)?;
    let key_bits = u32_at(header + 16)? as usize;
    if !matches!(alg_id, 0x660E..=0x6610) || !matches!(alg_hash, 0 | 0x8004) {
        return Err(DocxError::UnsupportedEncryption(format!(
            "algorithm {alg_id:#x} / hash {alg_hash:#x}"
        )));
    }
    let verifier = header
        .checked_add(header_size)
        .ok_or_else(|| malformed("header size"))?;
    let salt_size = u32_at(verifier)? as usize;
    if salt_size != 16 {
        return Err(malformed("salt size"));
    }
    let field = |from: usize, len: usize| {
        info.get(from..from + len)
            .ok_or_else(|| malformed("truncated verifier"))
    };
    let salt = field(verifier + 4, 16)?;
    let enc_verifier = field(verifier + 20, 16)?;
    let hash_size = u32_at(verifier + 36)? as usize;
    let enc_hash = field(verifier + 40, 32)?;

    let h = HashAlg::Sha1.password_hash(salt, password, 50_000);
    let h_final = HashAlg::Sha1.digest(&[&h, &0u32.to_le_bytes()]);
    let xor_pad = |pad: u8| {
        let mut b = [pad; 64];
        for (x, y) in b.iter_mut().zip(&h_final) {
            *x ^= y;
        }
        HashAlg::Sha1.digest(&[&b])
    };
    let mut derived = xor_pad(0x36);
    derived.extend_from_slice(&xor_pad(0x5C));
    let key = AesKey::new(
        derived
            .get(..key_bits / 8)
            .ok_or_else(|| malformed("key size"))?,
    )?;
    let v = key.ecb_decrypt(enc_verifier);
    let vh = key.ecb_decrypt(enc_hash);
    let expected = HashAlg::Sha1.digest(&[&v]);
    if hash_size != expected.len() || vh.get(..expected.len()) != Some(expected.as_slice()) {
        return Err(DocxError::WrongPassword);
    }
    let (size, data) = package_size(package, max_len)?;
    finish_package(key.ecb_decrypt(data), size)
}

/// The `EncryptedPackage` stream's declared plaintext size (bounded by
/// `max_len` and by the ciphertext actually present) and its ciphertext.
fn package_size(package: &[u8], max_len: u64) -> Result<(usize, &[u8]), DocxError> {
    let head: [u8; 8] = package
        .get(..8)
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| malformed("EncryptedPackage header"))?;
    let size = u64::from_le_bytes(head);
    if size > max_len {
        return Err(DocxError::PackageTooLarge {
            limit: crate::PackageLimit::TotalBytes,
            max: max_len,
            part: Some("EncryptedPackage".into()),
        });
    }
    let data = &package[8..];
    if size > data.len() as u64 {
        return Err(malformed("EncryptedPackage shorter than its declared size"));
    }
    Ok((size as usize, data))
}

fn finish_package(mut out: Vec<u8>, size: usize) -> Result<Vec<u8>, DocxError> {
    if out.len() < size {
        return Err(malformed("EncryptedPackage shorter than its declared size"));
    }
    out.truncate(size);
    Ok(out)
}

/// Issue #345 — decrypt the encrypted package in compound file `cfb` with
/// `password`: the plaintext ZIP, or `WrongPassword` /
/// `UnsupportedEncryption` / `PackageTooLarge` (a declared size past
/// `max_len`).
pub fn decrypt_package(cfb: &[u8], password: &str, max_len: u64) -> Result<Vec<u8>, DocxError> {
    let cf =
        CompoundFile::parse(cfb).map_err(|e| DocxError::UnsupportedEncryption(e.to_string()))?;
    let read = |name: &str| -> Result<Vec<u8>, DocxError> {
        cf.stream(name)
            .ok_or(DocxError::CompoundFile)?
            .map_err(|e| DocxError::UnsupportedEncryption(e.to_string()))
    };
    let info = read("EncryptionInfo")?;
    let package = read("EncryptedPackage")?;
    let major = info.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let minor = info.get(2..4).map(|b| u16::from_le_bytes([b[0], b[1]]));
    match (major, minor) {
        (Some(4), Some(4)) => decrypt_agile(&info, &package, password, max_len),
        (Some(2..=4), Some(2)) => decrypt_standard(&info, &package, password, max_len),
        (Some(3 | 4), Some(3)) => Err(DocxError::UnsupportedEncryption(
            "extensible encryption".into(),
        )),
        (major, minor) => Err(DocxError::UnsupportedEncryption(format!(
            "EncryptionInfo version {}.{}",
            major.unwrap_or(0),
            minor.unwrap_or(0)
        ))),
    }
}

/// Test support: [`super::encrypt`] with "random" numbers that are always the
/// same ones, so that a fixture has the same bytes every time, and with a hash
/// and a number of rounds of the test's choice.
#[doc(hidden)]
pub mod test_encrypt {
    use super::HashAlg;

    /// `zip` encrypted with `password` (AES-256, `hash`, `spin` rounds).
    pub fn encrypt_agile(zip: &[u8], password: &str, hash: HashAlg, spin: u32) -> Vec<u8> {
        let mut last = 0u8;
        let mut counted = |bytes: &mut [u8]| {
            for byte in bytes {
                last = last.wrapping_mul(13).wrapping_add(7);
                *byte = last;
            }
            Ok(())
        };
        crate::opc::encrypt::agile(zip, password, hash, spin, &mut counted)
            .expect("the numbers never run out")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_known_vectors() {
        assert_eq!(base64_decode("TWFu").unwrap(), b"Man");
        assert_eq!(base64_decode("TWE=").unwrap(), b"Ma");
        assert_eq!(base64_decode("TQ==").unwrap(), b"M");
        assert_eq!(base64_decode(" T W\nFu ").unwrap(), b"Man");
        assert!(base64_decode("TW*u").is_none());
    }

    #[test]
    fn agile_round_trip_and_wrong_password() {
        let zip = crate::test_fixtures::docx_with_body("<w:p><w:r><w:t>secret</w:t></w:r></w:p>");
        for hash in [HashAlg::Sha1, HashAlg::Sha512] {
            let cfb = test_encrypt::encrypt_agile(&zip, "pass", hash, 1000);
            assert_eq!(decrypt_package(&cfb, "pass", u64::MAX).unwrap(), zip);
            assert!(matches!(
                decrypt_package(&cfb, "wrong", u64::MAX),
                Err(DocxError::WrongPassword)
            ));
            assert!(matches!(
                decrypt_package(&cfb, "pass", 100),
                Err(DocxError::PackageTooLarge { .. })
            ));
        }
    }

    /// RFC 2202 (SHA-1) and RFC 4231: a short key, and one longer than a
    /// block of the hash.
    #[test]
    fn hmac_answers_the_rfc_s_vectors() {
        let hex = |bytes: Vec<u8>| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let (jefe, question) = (b"Jefe".as_slice(), b"what do ya want for nothing?");
        let long = b"Test Using Larger Than Block-Size Key - Hash Key First";
        for (hash, key, message, mac) in [
            (
                HashAlg::Sha1,
                jefe,
                question.as_slice(),
                "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79",
            ),
            (
                HashAlg::Sha1,
                &[0xaa; 80],
                long,
                "aa4ae5e15272d00e95705637ce8a3b55ed402112",
            ),
            (
                HashAlg::Sha256,
                jefe,
                question,
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
            ),
            (
                HashAlg::Sha256,
                &[0xaa; 131],
                long,
                "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
            ),
            (
                HashAlg::Sha384,
                jefe,
                question,
                "af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e\
                 8e2240ca5e69e2c78b3239ecfab21649",
            ),
            (
                HashAlg::Sha512,
                jefe,
                question,
                "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea250554\
                 9758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737",
            ),
            (
                HashAlg::Sha512,
                &[0xaa; 131],
                long,
                "80b24263c7c1a3ebb71493c1dd7be8b49b46d1f41b4aeec1121b013783f8f352\
                 6b56d037e05f2598bd0fd2215d6a1e5295e64f73f63f0aec8b915a985d786598",
            ),
        ] {
            assert_eq!(hex(hash.hmac(key, message)), mac, "{hash:?}");
        }
    }

    /// Issue #445: the right password, but not the package the checksum was
    /// made of. No bit of the package may differ, its size included; a wrong
    /// password is still a wrong password.
    #[test]
    fn a_changed_package_is_refused() {
        let zip = crate::test_fixtures::docx_with_body("<w:p><w:r><w:t>secret</w:t></w:r></w:p>");
        let file = test_encrypt::encrypt_agile(&zip, "pass", HashAlg::Sha512, 100);
        let cf = CompoundFile::parse(&file).unwrap();
        let info = cf.stream("EncryptionInfo").unwrap().unwrap();
        let package = cf.stream("EncryptedPackage").unwrap().unwrap();
        assert_eq!(
            decrypt_agile(&info, &package, "pass", u64::MAX).unwrap(),
            zip
        );
        for at in [0, 8, 24, package.len() / 2, package.len() - 1] {
            let mut changed = package.clone();
            changed[at] ^= 1;
            let refused = decrypt_agile(&info, &changed, "pass", u64::MAX);
            assert!(matches!(refused, Err(DocxError::IntegrityFailed)), "{at}");
            let refused = decrypt_agile(&info, &changed, "wrong", u64::MAX);
            assert!(matches!(refused, Err(DocxError::WrongPassword)), "{at}");
        }
        let cut = &package[..package.len() - 16];
        assert!(matches!(
            decrypt_agile(&info, cut, "pass", u64::MAX),
            Err(DocxError::IntegrityFailed)
        ));

        /* The schema lets a producer leave the checksum out (2.3.4.10); half
        of one, or one that is no base64, is no descriptor. */
        let text = String::from_utf8(info[8..].to_vec()).unwrap();
        let start = text.find("<dataIntegrity").unwrap();
        let end = start + text[start..].find("/>").unwrap() + 2;
        let with = |integrity: &str| {
            let text = format!("{}{integrity}{}", &text[..start], &text[end..]);
            [&info[..8], text.as_bytes()].concat()
        };
        assert_eq!(
            decrypt_agile(&with(""), &package, "pass", u64::MAX).unwrap(),
            zip
        );
        for damaged in [
            r#"<dataIntegrity encryptedHmacKey="AAAA"/>"#,
            r#"<dataIntegrity encryptedHmacKey="AAAA" encryptedHmacValue="*"/>"#,
        ] {
            assert!(matches!(
                decrypt_agile(&with(damaged), &package, "pass", u64::MAX),
                Err(DocxError::UnsupportedEncryption(_))
            ));
        }
    }

    /// Given the random numbers of a file Word wrote, [`super::super::encrypt`]
    /// writes that file: the same descriptor and the same encrypted package.
    /// Local corpus only (Apache POI's test data), skipped when absent.
    #[test]
    fn with_word_s_numbers_the_file_is_word_s() {
        let dir = "/data/corpus/files/apache-poi-test-data-document";
        let Ok(word) = std::fs::read(format!("{dir}/bug53475-password-is-pass.docx")) else {
            return;
        };
        let cf = CompoundFile::parse(&word).unwrap();
        let info = cf.stream("EncryptionInfo").unwrap().unwrap();
        let package = cf.stream("EncryptedPackage").unwrap().unwrap();
        let d = parse_agile(&info).unwrap();
        let hash = d.pw_hash.unwrap();
        let h = hash.password_hash(&d.pw_salt, "pass", d.pw_spin);
        let plain = |block: &[u8], data: &[u8]| {
            let key = AesKey::new(&hash.block_key(&h, block, d.pw_key_bits / 8)).unwrap();
            key.cbc_decrypt(&d.pw_salt, data)
        };
        let verifier = plain(&BLOCK_VERIFIER_INPUT, &d.verifier_input);
        let secret = plain(&BLOCK_KEY, &d.encrypted_key);
        let (hmac_key, _) = d.integrity.as_ref().expect("Word writes one");
        let iv = hash.block_iv(&d.key_salt, &BLOCK_HMAC_KEY, 16);
        let hmac_key = AesKey::new(&secret).unwrap().cbc_decrypt(&iv, hmac_key);

        let mut numbers: Vec<u8> = [&d.key_salt, &d.pw_salt, &verifier, &secret, &hmac_key]
            .iter()
            .flat_map(|n| n.iter().copied())
            .collect();
        let mut of_word = |bytes: &mut [u8]| {
            bytes.copy_from_slice(&numbers[..bytes.len()]);
            numbers.drain(..bytes.len());
            Ok(())
        };
        let zip = decrypt_package(&word, "pass", u64::MAX).unwrap();
        let ours = crate::opc::encrypt::agile(&zip, "pass", hash, d.pw_spin, &mut of_word).unwrap();
        let ours = CompoundFile::parse(&ours).unwrap();
        let package_of_ours = ours.stream("EncryptedPackage").unwrap().unwrap();
        /* What fills the last block up is Word's own, and the checksum is over
        it too: everything in front of that block is the same. */
        assert_eq!(package.len(), package_of_ours.len());
        let last = package.len() - 16;
        assert!(package[..last] == package_of_ours[..last]);
        let info_of_ours = ours.stream("EncryptionInfo").unwrap().unwrap();
        let without_checksum = |info: &[u8]| {
            let text = String::from_utf8(info.to_vec()).unwrap();
            let (front, rest) = text.split_once(" encryptedHmacValue=\"").unwrap();
            format!("{front}{}", rest.split_once('"').unwrap().1)
        };
        assert_eq!(without_checksum(&info_of_ours), without_checksum(&info));
    }

    /// The Apache POI password fixtures (Office-written, local corpus only —
    /// skipped when absent): `bug53475-password-is-pass.docx` (agile) opens
    /// with `pass`, `…-solrcell.docx` with `solrcell`; a wrong password is
    /// `WrongPassword`. Also prints the native spin cost.
    #[test]
    fn office_written_password_fixtures_decrypt() {
        let dir = "/data/corpus/files/apache-poi-test-data-document";
        for (name, pw) in [
            ("bug53475-password-is-pass.docx", "pass"),
            ("bug53475-password-is-solrcell.docx", "solrcell"),
        ] {
            let Ok(bytes) = std::fs::read(format!("{dir}/{name}")) else {
                continue;
            };
            let t = std::time::Instant::now();
            let zip = decrypt_package(&bytes, pw, u64::MAX).expect(name);
            eprintln!("{name}: decrypted {} bytes in {:?}", zip.len(), t.elapsed());
            assert!(zip.starts_with(b"PK\x03\x04"), "{name}");
            assert!(matches!(
                decrypt_package(&bytes, "nope", u64::MAX),
                Err(DocxError::WrongPassword)
            ));
        }
    }

    /// Reference cost of the key derivation Office uses (100 000 spins):
    /// `cargo test -p format-docx --release --lib spin_cost -- --ignored
    /// --nocapture`.
    #[test]
    #[ignore]
    fn spin_cost_reference() {
        for hash in [HashAlg::Sha1, HashAlg::Sha256, HashAlg::Sha512] {
            let t = std::time::Instant::now();
            let h = hash.password_hash(&[7u8; 16], "pass", 100_000);
            eprintln!(
                "{hash:?} x 100000 spins: {:?} ({} bytes)",
                t.elapsed(),
                h.len()
            );
        }
    }

    /// Hostile descriptors: a spin count past the spec maximum and
    /// truncated / garbage streams are refused without panicking.
    #[test]
    fn hostile_descriptors_are_refused() {
        let zip = crate::test_fixtures::docx_with_body("<w:p/>");
        let cfb = test_encrypt::encrypt_agile(&zip, "pass", HashAlg::Sha1, 10);
        let cf = CompoundFile::parse(&cfb).unwrap();
        let info = cf.stream("EncryptionInfo").unwrap().unwrap();
        let package = cf.stream("EncryptedPackage").unwrap().unwrap();
        let text = String::from_utf8_lossy(&info[8..])
            .replace("spinCount=\"10\"", "spinCount=\"4000000000\"");
        let mut huge = info[..8].to_vec();
        huge.extend_from_slice(text.as_bytes());
        assert!(decrypt_agile(&huge, &package, "pass", u64::MAX).is_err());
        /* Issue #1407 — a block or a key longer than there is one: refused
        before anything of that length is made. */
        for (is, says) in [
            ("blockSize=\"16\"", "blockSize=\"4098\""),
            ("blockSize=\"16\"", "blockSize=\"4000000000\""),
            ("keyBits=\"", "keyBits=\"4000000"),
        ] {
            let text = String::from_utf8_lossy(&info[8..]).into_owned();
            assert!(text.contains(is), "{text}");
            let mut large = info[..8].to_vec();
            large.extend_from_slice(text.replace(is, says).as_bytes());
            let refused = decrypt_agile(&large, &package, "pass", u64::MAX);
            assert!(
                matches!(refused, Err(DocxError::UnsupportedEncryption(_))),
                "{says}"
            );
        }
        for cut in [0, 4, 8, 20, 200, info.len() - 1] {
            let _ = decrypt_agile(&info[..cut], &package, "pass", u64::MAX);
            let _ = decrypt_standard(&info[..cut], &package, "pass", u64::MAX);
        }
        for cut in [0, 7, 8, 9, 100] {
            let _ = decrypt_agile(&info, &package[..cut.min(package.len())], "pass", u64::MAX);
        }
    }
}
