//! The 32 bits Word made of a password before it knew real hashes
//! ([MS-OFFCRYPTO] 2.3.7).
//!
//! They still matter in two places: a `.doc` with the old kind of encryption
//! (`format-doc`), and the password of a protected document, which Word hashes
//! only after it has been through here ([`super::protection_password`]).

/// The most characters of a password that count here.
pub const OLD_LIMIT: usize = 15;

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

/// The password as single bytes: the low one of each UTF-16 unit, the high one
/// where that is 0.
pub fn low_bytes(password: &str) -> Vec<u8> {
    let units = password.encode_utf16().take(OLD_LIMIT);
    let byte = |unit: u16| match unit.to_le_bytes() {
        [0, high] => high,
        [low, _] => low,
    };
    units.map(byte).collect()
}

/// 2.3.7.2 `CreateXorKey_Method1`. `None` for a password of no or of too many
/// characters.
pub fn xor_key(password: &[u8]) -> Option<u16> {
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
pub fn verifier(key: u16, password: &[u8]) -> u32 {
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
