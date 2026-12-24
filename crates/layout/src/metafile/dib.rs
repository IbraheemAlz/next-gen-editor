//! The bitmaps of a metafile, as files a browser can show. They are
//! device-independent bitmaps ([MS-WMF] 2.2.2.3 and 2.2.2.9): a header, the
//! colours, the pixels. The metafile keeps where they are; the pixels are read
//! when the picture is asked for.

use super::canvas::{Color, color};
use super::{Fields, MAX_BITMAP_PIXELS};

/// How the pixels lie over what is painted before them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Look {
    Plain,
    /// Nothing is painted where they have this colour.
    Without([u8; 3]),
    /// Together as opaque as `whole` of 255; with `own` each has an alpha as
    /// well, multiplied into its colour already.
    Mixed {
        whole: u8,
        own: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Dib {
    width: u32,
    height: u32,
    bottom_up: bool,
    /// Bits of a pixel.
    depth: u16,
    packing: Packing,
    /// Where each channel is in a pixel of 16 or 32 bits: red, green, blue,
    /// alpha.
    masks: [u32; 4],
    /// Where the colours are in the file, how many, and the bytes of each: 4
    /// or 3, or 2 for the numbers of a palette's colours.
    colors: usize,
    count: usize,
    entry: usize,
    /// Where the pixels are.
    bits: usize,
    /// What is painted of it: `[x, y, w, h]` from the top left corner.
    part: [u32; 4],
    look: Look,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Packing {
    None,
    /// Runs of equal pixels, of 8 or of 4 bits.
    Runs,
    /// A whole JPEG or PNG file, of this length.
    File(usize),
}

impl Dib {
    /// The bitmap whose header is at `at` of `file`. Its pixels are at `bits`,
    /// or right behind its colours. `usage` 1: the colours are numbers of a
    /// palette's.
    pub fn read(file: &[u8], at: usize, bits: Option<usize>, usage: u32) -> Option<Dib> {
        let f = Fields(file.get(at..)?);
        let size = f.usize(0)?;
        let old = size == 12;
        let (width, height, depth, packing) = if old {
            (i32::from(f.u16(4)?), i32::from(f.u16(6)?), f.u16(10)?, 0)
        } else if size >= 40 {
            (f.i32(4)?, f.i32(8)?, f.u16(14)?, f.u32(16)?)
        } else {
            return None;
        };
        let bottom_up = height > 0;
        let (width, height) = (u32::try_from(width).ok()?, height.unsigned_abs());
        let pixels = u64::from(width) * u64::from(height);
        if pixels == 0 || pixels > MAX_BITMAP_PIXELS {
            return None;
        }
        let masked = matches!(packing, 3 | 6);
        let count = match (old, f.usize(32)) {
            (false, Some(n)) if (1..=256).contains(&n) => n,
            _ if (1..=8).contains(&depth) => 1 << depth,
            _ => 0,
        };
        let masks = match (masked, depth) {
            (true, _) => {
                let alpha = if packing == 6 || size >= 56 {
                    f.u32(52)?
                } else {
                    0
                };
                [f.u32(40)?, f.u32(44)?, f.u32(48)?, alpha]
            }
            (false, 16) => [0x7C00, 0x3E0, 0x1F, 0],
            _ => [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000],
        };
        /* The masks stand in the longer headers, behind the short one. */
        let behind = match (masked && size == 40, packing) {
            (true, 6) => 16,
            (true, _) => 12,
            _ => 0,
        };
        let entry = match (usage, old) {
            (1, _) => 2,
            (_, true) => 3,
            _ => 4,
        };
        let colors = at.checked_add(size)?.checked_add(behind)?;
        let bits = bits.unwrap_or(colors.checked_add(count * entry)?);
        let there = file.len().checked_sub(bits)?;
        let packing = match (packing, depth) {
            (0, 1 | 4 | 8 | 16 | 24 | 32) | (3 | 6, 16 | 32) => Packing::None,
            (1, 8) | (2, 4) => Packing::Runs,
            (4 | 5, _) => Packing::File(f.usize(20)?.min(there)),
            _ => return None,
        };
        let stride = (width as usize * usize::from(depth)).div_ceil(32) * 4;
        if packing == Packing::None && stride.checked_mul(height as usize)? > there {
            return None;
        }
        Some(Dib {
            width,
            height,
            bottom_up,
            depth,
            packing,
            masks,
            colors,
            count,
            entry,
            bits,
            part: [0, 0, width, height],
            look: Look::Plain,
        })
    }

    /// Only `[x, y, w, h]` of it is painted. `from_below`: a bitmap whose first
    /// line is the lowest is also counted from there. `None`: nothing of it.
    pub fn part(mut self, [x, y, w, h]: [f64; 4], from_below: bool) -> Option<Dib> {
        let y = if from_below && self.bottom_up {
            f64::from(self.height) - y - h
        } else {
            y
        };
        let cut = |at: f64, len: f64, all: u32| {
            let from = at.clamp(0.0, f64::from(all)) as u32;
            let to = (at + len).clamp(0.0, f64::from(all)) as u32;
            (to > from).then_some((from, to - from))
        };
        let (x, w) = cut(x, w, self.width)?;
        let (y, h) = cut(y, h, self.height)?;
        self.part = [x, y, w, h];
        Some(self)
    }

    pub fn shown(mut self, look: Look) -> Dib {
        self.look = look;
        self
    }

    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// The colour a small bitmap has from afar.
    pub fn average(&self, file: &[u8]) -> Option<Color> {
        if self.pixels() > 4_096 {
            return None;
        }
        let samples = self.samples(file, 3)?;
        let count = (samples.len() / 3).max(1);
        let mean = |i: usize| {
            let sum: usize = samples
                .iter()
                .skip(i)
                .step_by(3)
                .map(|v| usize::from(*v))
                .sum();
            (sum / count) as u8
        };
        Some([mean(0), mean(1), mean(2), 255])
    }

    /// A file with the painted part: PNG, or what the bitmap itself holds.
    pub fn png(&self, file: &[u8]) -> Option<Vec<u8>> {
        if let Packing::File(len) = self.packing {
            return Some(file.get(self.bits..self.bits.checked_add(len)?)?.to_vec());
        }
        let channels = if self.look == Look::Plain { 3 } else { 4 };
        let samples = self.samples(file, channels)?;
        let [_, _, w, h] = self.part;
        engine::png_file(w, h, channels, &samples)
    }

    /// The painted part, row by row from the top, `channels` bytes a pixel.
    fn samples(&self, file: &[u8], channels: usize) -> Option<Vec<u8>> {
        let table = self.table(file)?;
        let bits = file.get(self.bits..)?;
        let unpacked;
        let (rows, stride, depth) = match self.packing {
            Packing::None => {
                let row = self.width as usize * usize::from(self.depth);
                (bits, row.div_ceil(32) * 4, self.depth)
            }
            Packing::Runs => {
                unpacked = self.unpacked(bits);
                (unpacked.as_slice(), self.width as usize, 8)
            }
            Packing::File(_) => return None,
        };
        let [px, py, pw, ph] = self.part;
        let mut out = Vec::with_capacity(pw as usize * ph as usize * channels);
        for y in py..py + ph {
            let line = if self.bottom_up {
                self.height - 1 - y
            } else {
                y
            } as usize;
            let row = rows.get(line * stride..(line + 1) * stride)?;
            for x in px as usize..(px + pw) as usize {
                let rgba = self.pixel(row, x, depth, &table)?;
                out.extend_from_slice(self.seen(rgba).get(..channels)?);
            }
        }
        Some(out)
    }

    fn pixel(&self, row: &[u8], x: usize, depth: u16, table: &[Color]) -> Option<Color> {
        let of_table = |i: u8| table.get(usize::from(i)).copied().unwrap_or([0, 0, 0, 255]);
        Some(match depth {
            1 => of_table(row.get(x / 8)? >> (7 - x % 8) & 1),
            4 => of_table(row.get(x / 2)? >> (4 * (1 - x % 2)) & 15),
            8 => of_table(*row.get(x)?),
            24 => {
                let p = row.get(3 * x..3 * x + 3)?;
                [p[2], p[1], p[0], 255]
            }
            _ => {
                let bytes = usize::from(depth / 8);
                let p = row.get(bytes * x..bytes * (x + 1))?;
                let v = p.iter().rev().fold(0u32, |v, b| v << 8 | u32::from(*b));
                self.masks.map(|mask| channel(v, mask))
            }
        })
    }

    fn seen(&self, [r, g, b, a]: Color) -> Color {
        match self.look {
            Look::Plain => [r, g, b, 255],
            Look::Without(c) if c == [r, g, b] => [r, g, b, 0],
            Look::Without(_) => [r, g, b, 255],
            Look::Mixed { whole, own: false } => [r, g, b, whole],
            Look::Mixed { whole, own: true } => {
                let own = |v: u8| (u16::from(v) * 255 / u16::from(a.max(1))).min(255) as u8;
                let a = u16::from(a) * u16::from(whole) / 255;
                [own(r), own(g), own(b), a as u8]
            }
        }
    }

    fn table(&self, file: &[u8]) -> Option<Vec<Color>> {
        let f = Fields(file.get(self.colors..)?);
        let entry = |i: usize| match self.entry {
            /* The palette is not kept: from black to white. */
            2 => {
                let v = (i * 255 / (self.count - 1).max(1)) as u8;
                Some([v, v, v, 255])
            }
            size => {
                let bgr = f.bytes(i * size, 3)?;
                Some([bgr[2], bgr[1], bgr[0], 255])
            }
        };
        (0..self.count).map(entry).collect()
    }

    /// The runs written out, a byte for every pixel, in the order of the file.
    fn unpacked(&self, bits: &[u8]) -> Vec<u8> {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut out = vec![0; w * h];
        let (mut x, mut y, mut at) = (0usize, 0usize, 0usize);
        let wide = self.depth == 8;
        while let Some(&[n, v]) = bits.get(at..at + 2)
            && y < h
        {
            at += 2;
            let mut put = |x: &mut usize, v: u8| {
                if *x < w {
                    out[y * w + *x] = v;
                }
                *x += 1;
            };
            match (n, v) {
                (1.., _) => {
                    for i in 0..n {
                        let half = if i % 2 == 0 { v >> 4 } else { v & 15 };
                        put(&mut x, if wide { v } else { half });
                    }
                }
                (0, 0) => (x, y) = (0, y + 1),
                (0, 1) => break,
                (0, 2) => {
                    let Some(&[dx, dy]) = bits.get(at..at + 2) else {
                        break;
                    };
                    x += usize::from(dx);
                    y += usize::from(dy);
                    at += 2;
                }
                (0, n) => {
                    let n = usize::from(n);
                    let len = if wide { n } else { n.div_ceil(2) };
                    let Some(raw) = bits.get(at..at + len) else {
                        break;
                    };
                    for i in 0..n {
                        let v = if wide {
                            raw[i]
                        } else {
                            raw[i / 2] >> (4 * (1 - i % 2)) & 15
                        };
                        put(&mut x, v);
                    }
                    at += len.next_multiple_of(2);
                }
            }
        }
        out
    }
}

/// The bits of `mask` in `v`, as a number up to 255.
fn channel(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 255;
    }
    let shift = mask.trailing_zeros();
    let most = u64::from(mask >> shift);
    (u64::from((v & mask) >> shift) * 255 / most).min(255) as u8
}

/// The colour a brush made of the bitmap at `at` has from afar.
pub(super) fn pattern(file: &[u8], at: usize, bits: Option<usize>, usage: u32) -> Color {
    Dib::read(file, at, bits, usage)
        .and_then(|dib| dib.average(file))
        .unwrap_or(color(0x0080_8080))
}
