//! The stream cipher RC4 and the hash MD5 (RFC 1321), which only these old files
//! still need.

/// Turn `bytes` behind the first `from`, for which the key stream runs all the
/// same.
pub(super) fn turn(bytes: &mut [u8], from: usize, key: &[u8]) {
    for (byte, mix) in bytes.iter_mut().zip(KeyStream::new(key)).skip(from) {
        *byte ^= mix;
    }
}

struct KeyStream {
    state: [u8; 256],
    i: u8,
    j: u8,
}

impl KeyStream {
    fn new(key: &[u8]) -> KeyStream {
        let mut state: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut j = 0u8;
        for (i, k) in (0..256).zip(key.iter().cycle()) {
            j = j.wrapping_add(state[i]).wrapping_add(*k);
            state.swap(i, usize::from(j));
        }
        KeyStream { state, i: 0, j: 0 }
    }
}

impl Iterator for KeyStream {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        self.i = self.i.wrapping_add(1);
        let i = usize::from(self.i);
        self.j = self.j.wrapping_add(self.state[i]);
        let j = usize::from(self.j);
        self.state.swap(i, j);
        let sum = self.state[i].wrapping_add(self.state[j]);
        Some(self.state[usize::from(sum)])
    }
}

/// `floor(2^32 * |sin(i + 1)|)`.
pub(super) const SINES: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

pub(super) fn md5(message: &[u8]) -> [u8; 16] {
    const TURNS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    /* A single 1 bit, zeros, and the length in bits at the end. */
    let size = (message.len() + 9).next_multiple_of(64);
    let mut padded = message.to_vec();
    padded.push(0x80);
    padded.resize(size - 8, 0);
    padded.extend((8 * message.len() as u64).to_le_bytes());

    let mut hash = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    for block in padded.chunks_exact(64) {
        let words: [u32; 16] =
            std::array::from_fn(|i| crate::le::u32_at(block, 4 * i).unwrap_or(0));
        let [mut a, mut b, mut c, mut d] = hash;
        for (i, sine) in SINES.into_iter().enumerate() {
            let (mixed, word) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), 5 * i + 1),
                2 => (b ^ c ^ d, 3 * i + 5),
                _ => (c ^ (b | !d), 7 * i),
            };
            let sum = [mixed, sine, words[word % 16]]
                .into_iter()
                .fold(a, u32::wrapping_add);
            let turned = b.wrapping_add(sum.rotate_left(TURNS[i / 16][i % 4]));
            (a, d, c, b) = (d, c, b, turned);
        }
        for (sum, part) in hash.iter_mut().zip([a, b, c, d]) {
            *sum = sum.wrapping_add(part);
        }
    }
    let mut out = [0; 16];
    for (bytes, word) in out.chunks_exact_mut(4).zip(hash) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    out
}
