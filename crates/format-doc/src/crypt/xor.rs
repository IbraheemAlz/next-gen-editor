//! XOR obfuscation, method 2 ([MS-OFFCRYPTO] 2.3.7): the password is 1 to 15
//! single bytes, and 16 bytes made of them are mixed into the streams.

use super::OLD_LIMIT;
use crate::cp1252;
use format_docx::old_password::low_bytes;
pub(crate) use format_docx::old_password::{verifier, xor_key as key};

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
    [code_page.collect(), Some(low_bytes(password))]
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
