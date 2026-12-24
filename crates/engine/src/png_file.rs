//! Issue #1082 - a PNG file around plain samples, for the pictures the editor
//! decodes itself (a TIFF, a bitmap inside a metafile): every browser reads
//! it, and so does the PDF export. The samples are stored, not compressed:
//! the file lives as long as it takes to decode it.

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

static CRC: [u32; 256] = crc_table();

fn crc(data: &[u8]) -> u32 {
    !data
        .iter()
        .fold(!0u32, |c, &b| CRC[usize::from(c as u8 ^ b)] ^ (c >> 8))
}

/// A zlib stream of stored blocks (RFC 1950, RFC 1951 3.2.4).
struct Stored<'a> {
    out: &'a mut Vec<u8>,
    /// Bytes still to come, and those of them in the open block.
    left: usize,
    in_block: usize,
    a: u32,
    b: u32,
}

impl Stored<'_> {
    fn push(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.in_block == 0 {
                let len = self.left.min(0xFFFF);
                let last = u8::from(len == self.left);
                self.out.push(last);
                self.out.extend_from_slice(&(len as u16).to_le_bytes());
                self.out.extend_from_slice(&(!(len as u16)).to_le_bytes());
                self.in_block = len;
            }
            /* The sums stay below 2^32 for this many bytes. */
            let (now, rest) = data.split_at(data.len().min(self.in_block).min(5552));
            for &v in now {
                self.a += u32::from(v);
                self.b += self.a;
            }
            self.a %= 65_521;
            self.b %= 65_521;
            self.out.extend_from_slice(now);
            self.in_block -= now.len();
            self.left -= now.len();
            data = rest;
        }
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], write: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(kind);
    write(out);
    let len = (out.len() - start - 8) as u32;
    out[start..start + 4].copy_from_slice(&len.to_be_bytes());
    let sum = crc(&out[start + 4..]);
    out.extend_from_slice(&sum.to_be_bytes());
}

/// The PNG file of `width` x `height` pixels of 8 bits a channel: 1 (grey), 3
/// (RGB) or 4 (RGBA) channels, row by row from the top. `None` when the
/// numbers do not fit each other.
pub fn png_file(width: u32, height: u32, channels: usize, samples: &[u8]) -> Option<Vec<u8>> {
    let color = match channels {
        1 => 0u8,
        3 => 2,
        4 => 6,
        _ => return None,
    };
    let row = (width as usize).checked_mul(channels)?;
    let whole = row.checked_mul(height as usize)?;
    /* A chunk is at most 2^31 - 1 bytes. */
    if whole == 0 || samples.len() != whole || whole > 1 << 30 {
        return None;
    }
    let left = whole + height as usize;
    let mut out = Vec::with_capacity(left + left / 0xFFFF * 5 + 100);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    chunk(&mut out, b"IHDR", |out| {
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[8, color, 0, 0, 0]);
    });
    chunk(&mut out, b"IDAT", |out| {
        out.extend_from_slice(&[0x78, 0x01]);
        let mut z = Stored {
            out,
            left,
            in_block: 0,
            a: 1,
            b: 0,
        };
        for line in samples.chunks_exact(row) {
            z.push(&[0]);
            z.push(line);
        }
        let sum = z.b << 16 | z.a;
        out.extend_from_slice(&sum.to_be_bytes());
    });
    chunk(&mut out, b"IEND", |_| {});
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sums_are_the_published_ones() {
        assert_eq!(crc(b"123456789"), 0xCBF4_3926);
        let mut out = Vec::new();
        let mut z = Stored {
            out: &mut out,
            left: 9,
            in_block: 0,
            a: 1,
            b: 0,
        };
        z.push(b"Wikipedia");
        assert_eq!(z.b << 16 | z.a, 0x11E6_0398);
        assert_eq!(&out[..5], &[1, 9, 0, 0xF6, 0xFF]);
    }

    #[test]
    fn numbers_that_do_not_fit_make_no_file() {
        assert!(png_file(2, 2, 3, &[0; 12]).is_some());
        for (w, h, c, n) in [
            (2, 2, 3, 11),
            (0, 2, 3, 0),
            (2, 2, 2, 8),
            (u32::MAX, 9, 4, 3),
        ] {
            assert!(png_file(w, h, c, &vec![0; n]).is_none(), "{w} x {h} x {c}");
        }
    }
}
