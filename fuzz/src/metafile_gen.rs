//! Issue #1082 — Windows metafiles out of random bytes. A few of them never
//! are one, so the bytes become the records behind a good header: the first
//! of each picks a call the player knows, the next says how much is handed to
//! it, and that is either taken as it comes or one byte to a number, so that
//! counts and coordinates are small enough to be drawn.

#[allow(dead_code)]
#[path = "../../crates/layout/src/metafile/test_files.rs"]
mod test_files;
use test_files::{Emf, Wmf, dib};

/// The calls of [MS-WMF] 2.3 that draw or change what is drawn.
const WMF_CALLS: [u16; 42] = [
    0x001E, 0x0102, 0x0103, 0x0104, 0x0106, 0x0107, 0x0127, 0x012D, 0x012E, 0x0142, 0x01F0, 0x0201,
    0x0209, 0x020B, 0x020C, 0x020D, 0x020E, 0x0213, 0x0214, 0x02FA, 0x02FB, 0x02FC, 0x0324, 0x0325,
    0x0410, 0x0412, 0x0415, 0x0416, 0x0418, 0x041B, 0x0521, 0x0538, 0x061C, 0x061D, 0x0817, 0x081A,
    0x0830, 0x0940, 0x0A32, 0x0B41, 0x0D33, 0x0F43,
];

/// The number of an input's records that are played.
const MAX_RECORDS: usize = 400;

/// An EMF and a WMF made of `data`.
pub fn files(data: &[u8]) -> [Vec<u8>; 2] {
    let mut emf = Emf::new(300, 200);
    let mut wmf = Wmf::new(300, 200);
    let mut rest = data;
    for _ in 0..MAX_RECORDS {
        let [call, len, tail @ ..] = rest else {
            break;
        };
        let (p, next) = tail.split_at(usize::from(len & 0x3F).min(tail.len()));
        rest = next;
        let small = |b: &u8| i32::from(*b as i8);
        (emf, wmf) = match (call, len >> 6) {
            (0xFF, _) => {
                let dib = bitmap(p);
                let to = [10, 10, 100, 80];
                let mut call = vec![0; 22];
                call[..4].copy_from_slice(&0x00CC_0020_u32.to_le_bytes());
                call.extend_from_slice(&dib);
                (
                    emf.bitmap(&dib, (2, 2), to, 0x00CC_0020),
                    wmf.record(0x0F43, &call),
                )
            }
            (call, 0) => (
                emf.record(1 + u32::from(call % 122), p),
                wmf.record(WMF_CALLS[usize::from(*call) % WMF_CALLS.len()], p),
            ),
            (call, _) => {
                let long: Vec<i32> = p.iter().map(small).collect();
                let short: Vec<i16> = long.iter().map(|v| *v as i16).collect();
                (
                    emf.call(1 + u32::from(call % 122), &long),
                    wmf.call(WMF_CALLS[usize::from(*call) % WMF_CALLS.len()], &short),
                )
            }
        };
    }
    [emf.finish(), wmf.finish()]
}

/// A small bitmap of any depth and packing.
fn bitmap(p: &[u8]) -> Vec<u8> {
    let at = |i: usize| p.get(i).copied().unwrap_or(0);
    let side = |v: u8| i32::from(v as i8 % 20);
    let depth = [1, 4, 8, 16, 24, 32, 2, 0][usize::from(at(0) % 8)];
    let table = [[at(4), at(5), at(6)], [at(7), at(8), at(9)]];
    let rows = p.get(4..).unwrap_or_default().repeat(8);
    let packing = u32::from(at(3) % 7);
    dib::file(side(at(1)), side(at(2)), depth, packing, &table, &rows)
}

/// The seeds of `corpus/metafile_play/` (`examples/regen-seeds` writes them):
/// two whole files, and one input of records.
pub fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let pixels = dib::file(2, 2, 24, 0, &[], &[9; 16]);
    let emf = Emf::new(200, 100)
        .brush(1, [192, 0, 0])
        .pen(2, 3, [0, 0, 255])
        .call(43, &[0, 0, 100, 100])
        .points(85, &[(0, 0), (30, 20), (40, 20), (50, 50)])
        .call(59, &[])
        .call(54, &[10, 10])
        .call(60, &[])
        .call(67, &[1])
        .text("Total \u{0645}\u{062C}", 5, 5, 6, Some(7))
        .bitmap(&pixels, (2, 2), [110, 60, 80, 30], 0x00CC_0020)
        .finish();
    let wmf = Wmf::new(200, 100)
        .brush(0, [192, 0, 0])
        .font(1, -12, 178, "Arial")
        .call(0x0418, &[100, 200, 0, 0])
        .call(0x0817, &[0, 0, 50, 50, 60, 80, 0, 0])
        .text(b"\xE3\xD1", 20, 20)
        .finish();
    let records = [
        &[42, 0x44, 0, 0, 90, 60][..],
        &[
            0xFF, 0x14, 4, 2, 2, 0, 200, 0, 0, 0, 0, 200, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
        ],
        &[29, 0x44, 60, 90, 0, 0],
    ]
    .concat();
    vec![
        ("letterhead.emf", emf),
        ("logo.wmf", wmf),
        ("records", records),
    ]
}
