//! Writing an OLE compound file ([MS-CFB]): the container a document with a
//! password is saved in ([`super::encrypt`]).
//!
//! A version-3 file (512-byte sectors), laid out in one pass:
//!
//! ```text
//! header | directory | mini FAT | mini stream | the long streams | FAT | DIFAT
//! ```
//!
//! Streams shorter than 4096 bytes stand in the mini stream (2.7). The
//! objects of a storage form a balanced search tree in the order 2.6.4 says,
//! every node black, which the same section names as the simplest valid
//! colouring. A file past 109 FAT sectors (6.8 MB) names the others in DIFAT
//! sectors (2.5). No times and no class ids are written, so the bytes depend
//! on the content alone.

use std::cmp::Ordering;

use super::cfb::CFB_SIGNATURE;

const SECTOR: usize = 512;
const MINI_SECTOR: usize = 64;
/// Streams of this size and more have sectors of their own (2.2).
const MINI_CUTOFF: usize = 4096;
const DIR_ENTRY: usize = 128;
/// Sector numbers in one FAT (or mini FAT) sector.
const PER_FAT: usize = SECTOR / 4;
/// FAT sectors the header names itself, and those one DIFAT sector does.
const IN_HEADER: usize = 109;
const PER_DIFAT: usize = PER_FAT - 1;

const DIFSECT: u32 = 0xFFFF_FFFC;
const FATSECT: u32 = 0xFFFF_FFFD;
const END_OF_CHAIN: u32 = 0xFFFF_FFFE;
const FREE: u32 = 0xFFFF_FFFF;
const NO_ENTRY: u32 = 0xFFFF_FFFF;

/// An object of a storage, by its name: ASCII, at most 31 characters.
pub enum Object<'a> {
    Stream(&'a str, &'a [u8]),
    Storage(&'a str, Vec<Object<'a>>),
}

impl Object<'_> {
    fn name(&self) -> &str {
        match self {
            Object::Stream(name, _) | Object::Storage(name, _) => name,
        }
    }
}

/// The order of the names in a storage (2.6.4): the shorter one first, then
/// by the upper-case letters.
fn name_order(a: &str, b: &str) -> Ordering {
    debug_assert!(a.is_ascii() && b.is_ascii());
    a.len()
        .cmp(&b.len())
        .then_with(|| a.to_ascii_uppercase().cmp(&b.to_ascii_uppercase()))
}

/// A directory entry (2.6.1).
struct Entry<'a> {
    name: &'a str,
    /// 1 a storage, 2 a stream, 5 the root.
    kind: u8,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    data: &'a [u8],
}

impl<'a> Entry<'a> {
    fn new(name: &'a str, kind: u8, data: &'a [u8]) -> Self {
        Entry {
            name,
            kind,
            left: NO_ENTRY,
            right: NO_ENTRY,
            child: NO_ENTRY,
            start: 0,
            data,
        }
    }

    fn is_mini(&self) -> bool {
        self.kind == 2 && self.data.len() < MINI_CUTOFF
    }

    fn write(&self, size: usize, out: &mut Vec<u8>) {
        let at = out.len();
        for unit in self.name.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        let name_len = out.len() - at + 2;
        out.resize(at + 64, 0);
        out.extend_from_slice(&(name_len as u16).to_le_bytes());
        out.push(self.kind);
        out.push(1); // black
        for id in [self.left, self.right, self.child] {
            out.extend_from_slice(&id.to_le_bytes());
        }
        out.resize(at + 0x74, 0); // class id, state bits, times
        out.extend_from_slice(&self.start.to_le_bytes());
        out.extend_from_slice(&(size as u64).to_le_bytes());
    }
}

/// Put `objects` behind the entries there are, and answer the one on top of
/// their tree. Recursion follows the storages the caller wrote down.
fn add_objects<'a>(objects: &'a [Object<'a>], entries: &mut Vec<Entry<'a>>) -> u32 {
    let mut ids: Vec<(&str, u32)> = Vec::with_capacity(objects.len());
    for object in objects {
        let id = entries.len() as u32;
        let at = ids.partition_point(|(name, _)| name_order(name, object.name()).is_lt());
        ids.insert(at, (object.name(), id));
        match object {
            Object::Stream(name, data) => entries.push(Entry::new(name, 2, data)),
            Object::Storage(name, children) => {
                entries.push(Entry::new(name, 1, &[]));
                entries[id as usize].child = add_objects(children, entries);
            }
        }
    }
    let ids: Vec<u32> = ids.into_iter().map(|(_, id)| id).collect();
    balance(&ids, entries)
}

/// The search tree over `ids`, which are in order: the middle one on top.
fn balance(ids: &[u32], entries: &mut [Entry]) -> u32 {
    let mid = ids.len() / 2;
    let Some(&top) = ids.get(mid) else {
        return NO_ENTRY;
    };
    let left = balance(&ids[..mid], entries);
    let right = balance(&ids[mid + 1..], entries);
    let entry = &mut entries[top as usize];
    (entry.left, entry.right) = (left, right);
    top
}

/// Give `len` bytes a chain of sectors at the end of `fat`, and answer its
/// first one. Nothing takes no sector (2.1: the count matches the size).
fn chain(fat: &mut Vec<u32>, len: usize, sector: usize) -> u32 {
    if len == 0 {
        return END_OF_CHAIN;
    }
    let start = fat.len();
    let last = start + len.div_ceil(sector) - 1;
    fat.extend((start..last).map(|k| k as u32 + 1));
    fat.push(END_OF_CHAIN);
    start as u32
}

/// The compound file whose root storage holds `objects`.
pub fn compound_file(objects: &[Object]) -> Vec<u8> {
    let mut entries = vec![Entry::new("Root Entry", 5, &[])];
    entries[0].child = add_objects(objects, &mut entries);

    /* The mini stream: the short streams one after the other. */
    let mut mini_stream: Vec<u8> = Vec::new();
    let mut mini_fat: Vec<u32> = Vec::new();
    for entry in entries.iter_mut().filter(|e| e.is_mini()) {
        entry.start = chain(&mut mini_fat, entry.data.len(), MINI_SECTOR);
        mini_stream.extend_from_slice(entry.data);
        mini_stream.resize(mini_fat.len() * MINI_SECTOR, 0);
    }
    let mini_fat_sectors = mini_fat.len().div_ceil(PER_FAT);
    mini_fat.resize(mini_fat_sectors * PER_FAT, FREE);

    /* Every sector has its place before one byte is written. */
    let mut fat: Vec<u32> = Vec::new();
    let dir_start = chain(&mut fat, entries.len() * DIR_ENTRY, SECTOR);
    let mini_fat_start = chain(&mut fat, mini_fat.len() * 4, SECTOR);
    entries[0].start = chain(&mut fat, mini_stream.len(), SECTOR);
    for entry in entries.iter_mut().filter(|e| e.kind == 2 && !e.is_mini()) {
        entry.start = chain(&mut fat, entry.data.len(), SECTOR);
    }

    /* The FAT holds its own sectors too, and those of the DIFAT. */
    let content = fat.len();
    let (mut fat_sectors, mut difat_sectors) = (0, 0);
    loop {
        let fats = (content + fat_sectors + difat_sectors).div_ceil(PER_FAT);
        let difats = fats.saturating_sub(IN_HEADER).div_ceil(PER_DIFAT);
        if (fats, difats) == (fat_sectors, difat_sectors) {
            break;
        }
        (fat_sectors, difat_sectors) = (fats, difats);
    }
    let fat_start = content;
    let difat_start = content + fat_sectors;
    fat.extend(std::iter::repeat_n(FATSECT, fat_sectors));
    fat.extend(std::iter::repeat_n(DIFSECT, difat_sectors));
    let total = fat.len();
    fat.resize(fat_sectors * PER_FAT, FREE);

    let mut out = Vec::with_capacity((total + 1) * SECTOR);
    let put_all = |out: &mut Vec<u8>, numbers: &[u32]| {
        out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    };
    let pad = |out: &mut Vec<u8>| out.resize(out.len().div_ceil(SECTOR) * SECTOR, 0);

    /* The header (2.2). */
    out.extend_from_slice(&CFB_SIGNATURE);
    out.resize(0x18, 0);
    for half in [0x003E, 3, 0xFFFE, 9, 6, 0, 0, 0u16] {
        out.extend_from_slice(&half.to_le_bytes());
    }
    let difat_first = if difat_sectors == 0 {
        END_OF_CHAIN
    } else {
        difat_start as u32
    };
    put_all(
        &mut out,
        &[
            0, // directory sectors: not counted in version 3
            fat_sectors as u32,
            dir_start,
            0, // no transactions
            MINI_CUTOFF as u32,
            mini_fat_start,
            mini_fat_sectors as u32,
            difat_first,
            difat_sectors as u32,
        ],
    );
    /* The number of each FAT sector, in the header and then in the DIFAT. */
    let mut fat_numbers = (fat_start..difat_start).map(|n| n as u32);
    let mut next = || fat_numbers.next().unwrap_or(FREE);
    let in_header: Vec<u32> = (0..IN_HEADER).map(|_| next()).collect();
    put_all(&mut out, &in_header);

    for entry in &entries {
        let size = match entry.kind {
            5 => mini_stream.len(),
            _ => entry.data.len(),
        };
        entry.write(size, &mut out);
    }
    /* An entry nobody uses is empty but for its three neighbours. */
    while out.len() % SECTOR != 0 {
        let at = out.len();
        out.resize(at + 0x44, 0);
        put_all(&mut out, &[NO_ENTRY; 3]);
        out.resize(at + DIR_ENTRY, 0);
    }
    put_all(&mut out, &mini_fat);
    out.extend_from_slice(&mini_stream);
    pad(&mut out);
    for entry in entries.iter().filter(|e| e.kind == 2 && !e.is_mini()) {
        out.extend_from_slice(entry.data);
        pad(&mut out);
    }
    put_all(&mut out, &fat);
    for k in 1..=difat_sectors {
        let numbers: Vec<u32> = (0..PER_DIFAT).map(|_| next()).collect();
        put_all(&mut out, &numbers);
        let following = if k == difat_sectors {
            END_OF_CHAIN
        } else {
            (difat_start + k) as u32
        };
        put_all(&mut out, &[following]);
    }
    debug_assert_eq!(out.len(), (total + 1) * SECTOR);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opc::cfb::CompoundFile;

    fn bytes(len: usize, seed: usize) -> Vec<u8> {
        (0..len).map(|i| ((i * 7 + seed) % 251) as u8).collect()
    }

    /// Streams on both sides of every edge read back; one in a storage is
    /// none of the root's.
    #[test]
    fn streams_of_every_size_read_back() {
        let sizes = [0, 1, 63, 64, 65, 511, 512, 513, 4095, 4096, 4097, 70_000];
        let data: Vec<Vec<u8>> = sizes.iter().map(|&n| bytes(n, n)).collect();
        let names: Vec<String> = sizes.iter().map(|n| format!("Stream{n}")).collect();
        let mut objects: Vec<Object> = names
            .iter()
            .zip(&data)
            .map(|(name, data)| Object::Stream(name, data))
            .collect();
        objects.push(Object::Storage(
            "Inside",
            vec![
                Object::Stream("Deep", b"deep"),
                Object::Storage("Empty", vec![]),
            ],
        ));
        let file = compound_file(&objects);
        assert_eq!(file.len() % SECTOR, 0);
        let cf = CompoundFile::parse(&file).expect("parses");
        for (name, data) in names.iter().zip(&data) {
            assert_eq!(cf.stream(name).expect(name).expect(name), *data, "{name}");
        }
        assert!(!cf.has_stream("Deep"), "it stands in a storage");
    }

    #[test]
    fn a_file_without_streams_is_a_compound_file() {
        let file = compound_file(&[]);
        assert_eq!(file.len(), 3 * SECTOR, "header, directory, FAT");
        assert!(CompoundFile::parse(&file).is_ok());
    }

    /// Past 109 FAT sectors the DIFAT goes on in sectors of its own, and past
    /// 236 in a second one.
    #[test]
    fn long_streams_go_past_the_header_s_fat_list() {
        for megabytes in [7, 16] {
            let long = bytes(megabytes * 1024 * 1024 + 3, 5);
            let objects = [Object::Stream("Long", &long), Object::Stream("Short", b"s")];
            let file = compound_file(&objects);
            let difats = u32::from_le_bytes(file[0x48..0x4C].try_into().unwrap());
            assert_eq!(difats, if megabytes == 7 { 1 } else { 2 });
            let cf = CompoundFile::parse(&file).expect("parses");
            assert!(cf.stream("Long").unwrap().unwrap() == long);
            assert_eq!(cf.stream("Short").unwrap().unwrap(), b"s");
        }
    }

    /// 2.6.4: shorter names first, then by letter, case aside; found by the
    /// walk a reader makes that trusts that order.
    #[test]
    fn the_names_of_a_storage_are_a_search_tree() {
        let names = [
            "WordDocument",
            "1Table",
            "Data",
            "EncryptedPackage",
            "EncryptionInfo",
            "\u{6}DataSpaces",
            "encryption",
        ];
        let objects: Vec<Object> = names.iter().map(|n| Object::Stream(n, b"x")).collect();
        let mut entries = vec![Entry::new("Root Entry", 5, &[])];
        let top = add_objects(&objects, &mut entries);
        for name in names {
            let (mut at, mut steps) = (top, 0);
            loop {
                let entry = &entries[at as usize];
                at = match name_order(name, entry.name) {
                    Ordering::Equal => break,
                    Ordering::Less => entry.left,
                    Ordering::Greater => entry.right,
                };
                steps += 1;
                assert_ne!(at, NO_ENTRY, "{name:?} is not found");
            }
            assert!(steps <= 2, "{name:?}: seven names are three levels");
        }
        assert_eq!(name_order("abc", "ABC"), Ordering::Equal);
        assert_eq!(name_order("zz", "aaa"), Ordering::Less);
    }
}
