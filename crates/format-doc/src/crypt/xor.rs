//! XOR obfuscation, method 2 ([MS-OFFCRYPTO] 2.3.7): the password is 1 to 15
//! single bytes, and 16 bytes made of them are mixed into the streams.

use super::OLD_LIMIT;
use crate::cp1252;

/// By the length of the password.
const INITIAL_CODE: [u16; OLD_LIMIT] = [
    0xE1F0, 0x1D0F, 0xCC9C, 0x84C0, 0x110C, 0x0E10, 0xF1CE, 0x313E, 0x1872, 0xE139, 0xD40F, 0x84F9,
    0x280C, 0xA96A, 0x4EC3,
];

/// One row for each character a password can have, the last row for its last
/// character; one number for each of the seven low bits, the lowest first.
const XOR_MATRIX: [[u16; 7]; OLD_LIMIT] = [
    [0xAEFC, 0x4DD9, 0x9BB2, 0x2745, 0x4E8A, 0x9D14, 0x2A09],
    [0x7B61, 0xF6C2, 0xFDA5, 0xEB6B, 0xC6F7, 0x9DCF, 0x2BBF],
    [0x4563, 0x8AC6, 0x05AD, 0x0B5A, 0x16B4, 0x2D68, 0x5AD0],
    [0x0375, 0x06EA, 0x0DD4, 0x1BA8, 0x3750, 0x6EA0, 0xDD40],
    [0xD849, 0xA0B3, 0x5147, 0xA28E, 0x553D, 0xAA7A, 0x44D5],
    [0x6F45, 0xDE8A, 0xAD35, 0x4A4B, 0x9496, 0x390D, 0x721A],
    [0xEB23, 0xC667, 0x9CEF, 0x29FF, 0x53FE, 0xA7FC, 0x5FD9],
    [0x47D3, 0x8FA6, 0x0F6D, 0x1EDA, 0x3DB4, 0x7B68, 0xF6D0],
    [0xB861, 0x60E3, 0xC1C6, 0x93AD, 0x377B, 0x6EF6, 0xDDEC],
    [0x45A0, 0x8B40, 0x06A1, 0x0D42, 0x1A84, 0x3508, 0x6A10],
    [0xAA51, 0x4483, 0x8906, 0x022D, 0x045A, 0x08B4, 0x1168],
    [0x76B4, 0xED68, 0xCAF1, 0x85C3, 0x1BA7, 0x374E, 0x6E9C],
    [0x3730, 0x6E60, 0xDCC0, 0xA9A1, 0x4363, 0x86C6, 0x1DAD],
    [0x3331, 0x6662, 0xCCC4, 0x89A9, 0x0373, 0x06E6, 0x0DCC],
    [0x1021, 0x2042, 0x4084, 0x8108, 0x1231, 0x2462, 0x48C4],
];

/// What fills the 16 bytes behind the password.
const PAD: [u8; OLD_LIMIT] = [
    0xBB, 0xFF, 0xFF, 0xBA, 0xFF, 0xFF, 0xB9, 0x80, 0x00, 0xBE, 0x0F, 0x00, 0xBF, 0x0F, 0x00,
];

/// The bytes to mix with, when `password` has the verifier `l_key`.
pub(super) fn unlock(l_key: u32, password: &str) -> Option<[u8; 16]> {
    let ways = single_bytes(password).into_iter().flatten();
    let mut keys = ways.filter_map(|password| {
        let key = key(&password)?;
        (verifier(key, &password) == l_key).then(|| mix(key, &password))
    });
    keys.next()
}

/// The two ways a password becomes single bytes (2.3.7.4; a reader has to try
/// both): in the code page of the writer's system, here Windows-1252 if it has
/// all the characters, or as the low byte of each UTF-16 unit, the high one
/// where that is 0.
fn single_bytes(password: &str) -> [Option<Vec<u8>>; 2] {
    let code_page = password.chars().take(OLD_LIMIT).map(cp1252::encode);
    let low = password.encode_utf16().take(OLD_LIMIT).map(|unit| {
        let [low, high] = unit.to_le_bytes();
        if low == 0 { high } else { low }
    });
    [code_page.collect(), Some(low.collect())]
}

/// 2.3.7.2 `CreateXorKey_Method1`. `None` for a password of no or of too many
/// characters.
pub(crate) fn key(password: &[u8]) -> Option<u16> {
    let mut key = *INITIAL_CODE.get(password.len().checked_sub(1)?)?;
    for (byte, row) in password.iter().rev().zip(XOR_MATRIX.iter().rev()) {
        for (bit, code) in row.iter().enumerate() {
            if byte >> bit & 1 == 1 {
                key ^= code;
            }
        }
    }
    Some(key)
}

/// 2.3.7.4 `CreatePasswordVerifier_Method2`: the key, then the 16-bit verifier
/// of 2.3.7.1.
pub(crate) fn verifier(key: u16, password: &[u8]) -> u32 {
    let length = password.len() as u8;
    let hash = password
        .iter()
        .rev()
        .chain([&length])
        .fold(0u16, |v, byte| {
            (((v >> 14) & 1) | ((v << 1) & 0x7FFF)) ^ u16::from(*byte)
        });
    (u32::from(key) << 16) | u32::from(hash ^ 0xCE4B)
}

/// 2.3.7.5 `CreateXorArray_Method2`.
pub(crate) fn mix(key: u16, password: &[u8]) -> [u8; 16] {
    let mut filled = password.iter().chain(&PAD);
    let key = key.to_le_bytes();
    std::array::from_fn(|i| {
        let byte = filled.next().copied().unwrap_or(0);
        (byte ^ key[i % 2]).rotate_right(1)
    })
}

/// 2.3.7.6: turn `stream` behind its first `readable` bytes. A byte that is 0,
/// or would become 0, stays.
pub(super) fn turn(stream: &mut [u8], readable: usize, mix: &[u8; 16]) {
    for (byte, mix) in stream.iter_mut().zip(mix.iter().cycle()).skip(readable) {
        if *byte != 0 && *byte != *mix {
            *byte ^= mix;
        }
    }
}
