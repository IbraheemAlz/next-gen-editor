//! The drawing layer of Office's binary formats ([MS-ODRAW]): records, each a
//! header of 8 bytes and a body, that hold a document's shapes, what they look
//! like ([`Props`]) and its pictures ([`Blip`]). What Word adds (where a shape
//! stands, the text in it) is [`crate::art`]'s.
//!
//! A record that does not fit the bytes around it ends the list it is in.

use std::collections::BTreeMap;
use std::io::Read;

use crate::budget::Budget;
use crate::error::DocError;
use crate::le::{slice, u16_at, u32_at};

/// The record types (`recType`).
pub(crate) mod kind {
    pub(crate) const DGG: u16 = 0xF000;
    pub(crate) const STORE: u16 = 0xF001;
    pub(crate) const DRAWING: u16 = 0xF002;
    pub(crate) const GROUP: u16 = 0xF003;
    pub(crate) const SHAPE: u16 = 0xF004;
    pub(crate) const STORED_BLIP: u16 = 0xF007;
    /// The units the members of a group are placed in.
    pub(crate) const SPACE: u16 = 0xF009;
    pub(crate) const SHAPE_ID: u16 = 0xF00A;
    pub(crate) const PROPS: u16 = 0xF00B;
    /// Where a member stands in its group.
    pub(crate) const PLACE: u16 = 0xF00F;
    pub(crate) const PROPS_2: u16 = 0xF121;
    pub(crate) const PROPS_3: u16 = 0xF122;
}

/// A picture unpacked from the file is at most this large.
const MAX_UNPACKED: usize = 32 << 20;
/// Groups inside each other are read as deep as this.
const MAX_GROUPS: usize = 32;

/// A record ([MS-ODRAW] 2.2.1).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Record<'b> {
    pub(crate) instance: u16,
    pub(crate) kind: u16,
    pub(crate) body: &'b [u8],
}

impl<'b> Record<'b> {
    /// The record `b` starts with, and what stands behind it.
    pub(crate) fn first(b: &'b [u8]) -> Option<(Record<'b>, &'b [u8])> {
        let body = slice(b, 8, u32_at(b, 4)?)?;
        let record = Record {
            instance: u16_at(b, 0)? >> 4,
            kind: u16_at(b, 2)?,
            body,
        };
        Some((record, &b[8 + body.len()..]))
    }

    pub(crate) fn children(&self) -> impl Iterator<Item = Record<'b>> + use<'b> {
        records(self.body)
    }

    pub(crate) fn child(&self, kind: u16) -> Option<Record<'b>> {
        self.children().find(|r| r.kind == kind)
    }
}

/// The records `b` consists of, as far as they are whole.
pub(crate) fn records<'b>(b: &'b [u8]) -> impl Iterator<Item = Record<'b>> + use<'b> {
    let mut rest = b;
    std::iter::from_fn(move || {
        let (record, behind) = Record::first(rest)?;
        rest = behind;
        Some(record)
    })
}

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    u32_at(b, at).map(|v| v as i32)
}

/// The property tables of a shape (2.2.9 `FOPT`, 2.2.10, 2.2.11): the value
/// and the data of each property. A later table has the last word.
#[derive(Debug, Default)]
pub(crate) struct Props<'b>(BTreeMap<u16, (i32, &'b [u8])>);

/// `true` for the last property of each set, which holds its boolean ones
/// (2.3): a bit counts only when the one 16 places above it says so.
fn holds_flags(id: u16) -> bool {
    id & 0x3F == 0x3F
}

impl<'b> Props<'b> {
    /// Read `table`: as many 6-byte entries as its instance says, then the
    /// data of the entries that have some, in their order.
    fn add(&mut self, table: &Record<'b>) {
        let b = table.body;
        let count = usize::from(table.instance).min(b.len() / 6);
        let (entries, mut behind) = b.split_at(6 * count);
        for e in entries.chunks_exact(6) {
            let (Some(opid), Some(op)) = (u16_at(e, 0), i32_at(e, 2)) else {
                break;
            };
            let id = opid & 0x3FFF;
            let mut data: &[u8] = &[];
            if opid & 0x8000 != 0 {
                let len = data_len(id, op, behind).min(behind.len());
                (data, behind) = behind.split_at(len);
            }
            let own = self.0.entry(id).or_insert((0, &[]));
            if holds_flags(id) {
                /* The bits this table says nothing about stay. */
                let said = op as u32 >> 16;
                let said = said << 16 | said;
                own.0 = (own.0 as u32 & !said | op as u32 & said) as i32;
            } else {
                *own = (op, data);
            }
        }
    }

    /// The value of property `id`, when the shape has it.
    pub(crate) fn get(&self, id: u16) -> Option<i32> {
        self.0.get(&id).map(|(value, _)| *value)
    }

    /// The data of property `id`.
    pub(crate) fn data(&self, id: u16) -> &'b [u8] {
        self.0.get(&id).map_or(&[], |(_, data)| *data)
    }

    /// The text of property `id`: UTF-16 up to a NUL.
    pub(crate) fn text(&self, id: u16) -> Option<String> {
        let units: Vec<u16> = self
            .data(id)
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        let text = String::from_utf16_lossy(&units);
        (!text.is_empty()).then_some(text)
    }

    /// Bit `bit` of the boolean property `id`.
    pub(crate) fn flag(&self, id: u16, bit: u8) -> Option<bool> {
        let value = self.get(id)? as u32;
        (value >> (bit + 16) & 1 == 1).then_some(value >> bit & 1 == 1)
    }
}

/// The properties whose data is an array ([`elements`]).
const ARRAYS: [u16; 10] = [
    0x0145, 0x0146, 0x0151, 0x0152, 0x0155, 0x0156, 0x0157, 0x0197, 0x01CF, 0x0383,
];

/// How many bytes of `behind` belong to property `id`. Some writers do not
/// count the six bytes in front of an array.
fn data_len(id: u16, op: i32, behind: &[u8]) -> usize {
    let len = usize::try_from(op).unwrap_or(0);
    match array_head(behind) {
        Some((count, cb)) if ARRAYS.contains(&id) && len > 0 && count * cb == len => len + 6,
        _ => len,
    }
}

/// The number of elements of an array and the size of one.
fn array_head(b: &[u8]) -> Option<(usize, usize)> {
    let cb = match u16_at(b, 4)? {
        /* Two halves of a pair of coordinates. */
        0xFFF0 => 4,
        cb => usize::from(cb),
    };
    Some((usize::from(u16_at(b, 0)?), cb))
}

/// The elements of an array (2.2.51 `IMsoArray`), as many as there are.
pub(crate) fn elements(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    let (count, cb) = array_head(b).unwrap_or((0, 1));
    let bytes = b.get(6..).unwrap_or_default();
    bytes.chunks_exact(cb.max(1)).take(count)
}

/// An array of points (2.2.55 `POINT`): of 32-bit coordinates, or of 16-bit
/// ones.
pub(crate) fn points(b: &[u8]) -> Vec<(i32, i32)> {
    let half = |b: &[u8], at| u16_at(b, at).map(|v| i32::from(v as i16));
    elements(b)
        .map_while(|e| match e.len() {
            8 => Some((i32_at(e, 0)?, i32_at(e, 4)?)),
            4 => Some((half(e, 0)?, half(e, 2)?)),
            _ => None,
        })
        .collect()
}

/// What a shape is ([`Node::has`], 2.2.40 `FSP`).
pub(crate) mod flag {
    pub(crate) const DELETED: u32 = 0x0008;
    pub(crate) const FLIP_H: u32 = 0x0040;
    pub(crate) const FLIP_V: u32 = 0x0080;
}

/// A shape, or a group of them, which is what its first record says.
#[derive(Debug, Default)]
pub(crate) struct Node<'b> {
    /// `spid`: what the rest of the file calls it by.
    pub(crate) id: u32,
    /// What it looks like (2.4.24 `MSOSPT`).
    pub(crate) form: u16,
    flags: u32,
    pub(crate) props: Props<'b>,
    /// Left, top, right, bottom in the units of the group it is in.
    pub(crate) place: [i32; 4],
    /// Of a group: the box that its own members are placed in, in their units.
    pub(crate) space: [i32; 4],
    /// The shapes of a group, the lowest first.
    pub(crate) members: Vec<Node<'b>>,
    /// It is a group.
    pub(crate) is_group: bool,
    /// How many members are not among [`Self::members`]: groups too deep.
    pub(crate) left_out: u32,
}

impl<'b> Node<'b> {
    /// The shape alone: a group without its members.
    pub(crate) fn read(record: &Record<'b>) -> Option<Node<'b>> {
        let shape = match record.kind {
            kind::SHAPE => *record,
            kind::GROUP => record.child(kind::SHAPE)?,
            _ => return None,
        };
        let sides = |b: &[u8]| {
            let side = |i: usize| i32_at(b, 4 * i);
            Some([side(0)?, side(1)?, side(2)?, side(3)?])
        };
        let mut node = Node {
            is_group: record.kind == kind::GROUP,
            ..Node::default()
        };
        for r in shape.children() {
            match r.kind {
                kind::SHAPE_ID => {
                    node.form = r.instance;
                    node.id = u32_at(r.body, 0)?;
                    node.flags = u32_at(r.body, 4)?;
                }
                kind::PROPS | kind::PROPS_2 | kind::PROPS_3 => node.props.add(&r),
                kind::SPACE => node.space = sides(r.body)?,
                kind::PLACE => node.place = sides(r.body)?,
                _ => {}
            }
        }
        Some(node)
    }

    /// The shape with everything in it, paid for.
    fn read_all(
        record: &Record<'b>,
        depth: usize,
        budget: &mut Budget,
    ) -> Result<Option<Node<'b>>, DocError> {
        budget.object()?;
        let Some(mut node) = Node::read(record) else {
            return Ok(None);
        };
        /* The first record is the group itself. */
        for r in record.children().skip(1).take_while(|_| node.is_group) {
            if depth >= MAX_GROUPS {
                node.left_out += 1;
                continue;
            }
            let member = Node::read_all(&r, depth + 1, budget)?;
            node.members
                .extend(member.filter(|m| !m.has(flag::DELETED)));
        }
        Ok(Some(node))
    }

    pub(crate) fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
}

/// The shapes of a drawing (2.2.13 `OfficeArtDgContainer`), the lowest first.
pub(crate) fn shapes<'b>(
    drawing: &Record<'b>,
    budget: &mut Budget,
) -> Result<Vec<Node<'b>>, DocError> {
    let all = drawing
        .child(kind::GROUP)
        .filter(|_| drawing.kind == kind::DRAWING);
    /* The outermost group is the drawing itself. */
    let mut nodes = Vec::new();
    for r in all.into_iter().flat_map(|r| r.children().skip(1)) {
        let node = Node::read_all(&r, 1, budget)?;
        nodes.extend(node.filter(|n| !n.has(flag::DELETED)));
    }
    Ok(nodes)
}

/// A picture (2.2.23 `OfficeArtBlip`): what it is, and its bytes in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Blip<'b> {
    pub(crate) content_type: &'static str,
    pub(crate) form: Form<'b>,
}

/// How a picture stands in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form<'b> {
    /// As a file of its own would hold it.
    Whole(&'b [u8]),
    /// A bitmap without the header of a `.bmp` file.
    Bitmap(&'b [u8]),
    /// A metafile, `size` bytes long once it is unpacked.
    Metafile {
        data: &'b [u8],
        packed: bool,
        size: usize,
        /// Its width and height in EMU.
        extent: (i32, i32),
    },
}

impl<'b> Blip<'b> {
    pub(crate) fn read(record: &Record<'b>) -> Option<Blip<'b>> {
        /* One or two 16-byte identifiers in front; an odd instance has two. */
        let ids = if record.instance & 1 == 1 { 32 } else { 16 };
        let behind = record.body.get(ids..)?;
        let image = |content_type, form: fn(&'b [u8]) -> Form<'b>| {
            /* A tag byte, then the picture. */
            let data = behind.get(1..).filter(|d| !d.is_empty())?;
            Some(Blip {
                content_type,
                form: form(data),
            })
        };
        match record.kind {
            0xF01A | 0xF01B => {
                let (head, data) = behind.split_at_checked(34)?;
                Some(Blip {
                    content_type: if record.kind == 0xF01A {
                        "image/x-emf"
                    } else {
                        "image/x-wmf"
                    },
                    form: Form::Metafile {
                        data,
                        packed: head[32] == 0,
                        size: u32_at(head, 0)? as usize,
                        extent: (i32_at(head, 20)?, i32_at(head, 24)?),
                    },
                })
            }
            0xF01D | 0xF02A => image("image/jpeg", Form::Whole),
            0xF01E => image("image/png", Form::Whole),
            0xF01F => image("image/bmp", Form::Bitmap),
            0xF029 => image("image/tiff", Form::Whole),
            _ => None,
        }
    }

    /// The picture an entry of the store is (2.2.32 `OfficeArtFBSE`): behind
    /// its description, or in `delayed`, the stream the store points into.
    /// Some writers put the picture itself into the store.
    pub(crate) fn stored(entry: &Record<'b>, delayed: &'b [u8]) -> Option<Blip<'b>> {
        if entry.kind != kind::STORED_BLIP {
            return Blip::read(entry);
        }
        let name = usize::from(*entry.body.get(33)?);
        let inside = entry.body.get(36 + name..).and_then(Record::first);
        let (record, _) = inside.or_else(|| {
            let at = u32_at(entry.body, 28)?;
            Record::first(delayed.get(at as usize..)?)
        })?;
        Blip::read(&record)
    }

    /// The picture as it stands in the file.
    pub(crate) fn bytes(&self) -> &'b [u8] {
        match self.form {
            Form::Whole(data) | Form::Bitmap(data) | Form::Metafile { data, .. } => data,
        }
    }

    /// How many bytes [`Self::file`] is going to be, at most.
    pub(crate) fn size(&self) -> usize {
        match self.form {
            Form::Whole(d) | Form::Bitmap(d) => d.len(),
            Form::Metafile {
                data, packed, size, ..
            } => match packed {
                true => size.min(MAX_UNPACKED),
                false => data.len(),
            },
        }
    }

    /// The picture as a file.
    pub(crate) fn file(&self) -> Option<Vec<u8>> {
        match self.form {
            Form::Whole(data) => Some(data.to_vec()),
            Form::Bitmap(data) => bitmap_file(data),
            Form::Metafile {
                data,
                packed,
                extent,
                ..
            } => {
                let mut file = match self.content_type {
                    "image/x-wmf" => placeable_header(extent),
                    _ => Vec::new(),
                };
                if packed {
                    let head = file.len();
                    flate2::read::ZlibDecoder::new(data)
                        .take(self.size() as u64)
                        .read_to_end(&mut file)
                        .ok()?;
                    (file.len() > head).then_some(file)
                } else {
                    file.extend_from_slice(data);
                    Some(file)
                }
            }
        }
    }
}

/// `dib` behind the 14-byte header a `.bmp` file has: "BM", the size of the
/// file, and where the pixels begin (after the bitmap's own header, its masks
/// and its colour table).
fn bitmap_file(dib: &[u8]) -> Option<Vec<u8>> {
    let head = u32_at(dib, 0)? as usize;
    let table = if head == 12 {
        /* The oldest header: 16-bit sizes, three bytes to a colour. */
        match u16_at(dib, 10)? {
            bits @ 1..=8 => 3 << bits,
            _ => 0,
        }
    } else {
        let bits = u16_at(dib, 14)?;
        let masks = if head == 40 && u32_at(dib, 16)? == 3 {
            12
        } else {
            0
        };
        let used = u32_at(dib, 32)? as usize;
        let colors = match (used, bits) {
            (0, 1..=8) => 1 << bits,
            (n, _) => n.min(256),
        };
        masks + 4 * colors
    };
    let pixels = head.checked_add(table)?.checked_add(14)?;
    if pixels >= dib.len() + 14 {
        return None;
    }
    let mut file = Vec::with_capacity(dib.len() + 14);
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&((dib.len() + 14) as u32).to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&(pixels as u32).to_le_bytes());
    file.extend_from_slice(dib);
    Some(file)
}

/// The header that tells a `.wmf` file its size ([MS-WMF] 2.3.2.3
/// `META_PLACEABLE`), which the drawing layer leaves out.
fn placeable_header((width, height): (i32, i32)) -> Vec<u8> {
    let twips = |emu: i32| (emu / 635).clamp(0, i32::from(i16::MAX)) as u16;
    let words = [
        0xCDD7,
        0x9AC6,
        0,
        0,
        0,
        twips(width),
        twips(height),
        1_440,
        0,
        0,
    ];
    let sum = words.iter().fold(0, |sum, w| sum ^ w);
    words
        .iter()
        .chain([&sum])
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(instance: u16, kind: u16, body: &[u8]) -> Vec<u8> {
        let mut b = (instance << 4).to_le_bytes().to_vec();
        b.extend(kind.to_le_bytes());
        b.extend((body.len() as u32).to_le_bytes());
        b.extend(body);
        b
    }

    #[test]
    fn records_end_where_the_bytes_do() {
        let mut b = record(3, 0xF00B, &[1, 2]);
        b.extend(record(1, 0xF00A, &[]));
        b.extend([0, 0, 0x0A, 0xF0, 0xFF, 0xFF, 0xFF, 0xFF, 1]);
        let got: Vec<_> = records(&b).map(|r| (r.instance, r.kind, r.body)).collect();
        assert_eq!(got, [(3, 0xF00B, &[1, 2][..]), (1, 0xF00A, &[][..])]);
    }

    #[test]
    fn the_data_of_a_property_stands_behind_the_table() {
        let mut body = Vec::new();
        for (id, op) in [
            (0x4104u16, 7i32),
            (0x8380, 6),
            (0x8145, 8),
            (0x01BF, 0x10_0000),
        ] {
            body.extend(id.to_le_bytes());
            body.extend(op.to_le_bytes());
        }
        body.extend([b'H', 0, b'i', 0, 0, 0]);
        /* An array whose size was given without its head. */
        body.extend([2, 0, 2, 0, 0xF0, 0xFF, 1, 0, 0xFF, 0xFF, 3, 0, 4, 0]);
        let mut props = Props::default();
        props.add(&Record {
            instance: 4,
            kind: kind::PROPS,
            body: &body,
        });
        assert_eq!(props.get(0x0104), Some(7));
        assert_eq!(props.text(0x0380).as_deref(), Some("Hi"));
        assert_eq!(points(props.data(0x0145)), [(1, -1), (3, 4)]);
        assert_eq!(props.flag(0x01BF, 4), Some(false));
        assert_eq!(props.flag(0x01BF, 3), None);
        assert_eq!(props.get(0x0105), None);
    }

    #[test]
    fn a_table_that_claims_more_than_it_has_gives_what_is_there() {
        let mut props = Props::default();
        props.add(&Record {
            instance: 0xFFF,
            kind: kind::PROPS,
            body: &[0x45, 0x81, 0xFF, 0xFF, 0xFF, 0x7F, 9],
        });
        assert_eq!(props.data(0x0145), [9]);
        assert!(points(props.data(0x0145)).is_empty());
    }

    #[test]
    fn a_group_is_what_its_first_shape_says() {
        let shape = |id: u8, flags: u8| {
            let id = record(1, kind::SHAPE_ID, &[id, 0, 0, 0, flags, 0, 0, 0]);
            record(0, kind::SHAPE, &id)
        };
        let group = record(0, kind::GROUP, &[shape(5, 1), shape(6, 2)].concat());
        let all = [shape(1, 5), shape(2, 0x40), shape(3, 8), group].concat();
        let drawing = record(0, kind::DRAWING, &record(0, kind::GROUP, &all));
        let (drawing, _) = Record::first(&drawing).expect("whole");
        let mut budget = Budget::new(0, 0, 0);
        let nodes = shapes(&drawing, &mut budget).expect("paid for");
        let found: Vec<_> = nodes.iter().map(|n| (n.id, n.flags)).collect();
        assert_eq!(
            found,
            [(2, flag::FLIP_H), (5, 1)],
            "the deleted one is gone"
        );
        let members: Vec<_> = nodes[1].members.iter().map(|n| n.id).collect();
        assert_eq!((members, nodes[1].left_out), (vec![6], 0));
    }

    /// Groups inside each other without end: read as deep as the bound, and
    /// what is deeper is counted.
    #[test]
    fn groups_are_read_as_deep_as_the_bound() {
        let shape = record(1, kind::SHAPE_ID, &[5, 0, 0, 0, 1, 0, 0, 0]);
        let shape = record(0, kind::SHAPE, &shape);
        let mut group = shape.clone();
        for _ in 0..5_000 {
            group = record(0, kind::GROUP, &[shape.clone(), group].concat());
        }
        let drawing = record(0, kind::DRAWING, &group);
        let (drawing, _) = Record::first(&drawing).expect("whole");
        let mut budget = Budget::new(0, 0, 0);
        let nodes = shapes(&drawing, &mut budget).expect("paid for");
        let mut at = &nodes[0];
        let mut depth = 1;
        while let Some(member) = at.members.first() {
            (at, depth) = (member, depth + 1);
        }
        assert_eq!((depth, at.left_out), (MAX_GROUPS, 1));
    }

    /// A bit that a later table says nothing about keeps what an earlier one
    /// said.
    #[test]
    fn flags_of_several_tables_are_put_together() {
        let table = |value: u32| [&0x01FFu16.to_le_bytes()[..], &value.to_le_bytes()].concat();
        let mut props = Props::default();
        for value in [0x0018_0018, 0x0008_0000] {
            props.add(&Record {
                instance: 1,
                kind: kind::PROPS,
                body: &table(value).leak()[..],
            });
        }
        assert_eq!(props.flag(0x01FF, 3), Some(false));
        assert_eq!(props.flag(0x01FF, 4), Some(true));
        assert_eq!(props.flag(0x01FF, 5), None);
    }

    #[test]
    fn a_bitmap_gets_the_header_of_its_file() {
        /* 1 x 1 pixel, 8 bits, two colours. */
        let mut dib = vec![0; 40 + 8 + 4];
        dib[0] = 40;
        (dib[4], dib[8], dib[12], dib[14], dib[32]) = (1, 1, 1, 8, 2);
        let file = bitmap_file(&dib).expect("a bitmap");
        assert_eq!(&file[..2], b"BM");
        assert_eq!(u32_at(&file, 2), Some(14 + 52));
        assert_eq!(u32_at(&file, 10), Some(14 + 40 + 8));
        assert_eq!(&file[14..], &dib[..]);
        /* No room for the pixels: no picture. */
        assert_eq!(bitmap_file(&dib[..48]), None);
        assert_eq!(bitmap_file(&[0xFF; 60]), None);
    }

    #[test]
    fn a_metafile_is_unpacked_as_far_as_it_says() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(&[7; 5_000]).expect("packs");
        let packed = z.finish().expect("packs");
        let blip = |kind, size: u32| {
            let mut b = vec![0; 16];
            b.extend(size.to_le_bytes());
            b.extend([0; 16]);
            b.extend(
                [635i32 * 100, 635 * 50]
                    .iter()
                    .flat_map(|v| v.to_le_bytes()),
            );
            b.extend((packed.len() as u32).to_le_bytes());
            b.extend([0, 0xFE]);
            b.extend(&packed);
            record(0, kind, &b)
        };
        let emf = blip(0xF01A, 5_000);
        let (r, _) = Record::first(&emf).expect("whole");
        let read = Blip::read(&r).expect("a picture");
        assert_eq!(read.content_type, "image/x-emf");
        assert_eq!(read.file(), Some(vec![7; 5_000]));
        /* A size that is not true bounds what is unpacked. */
        let small = blip(0xF01A, 10);
        let (r, _) = Record::first(&small).expect("whole");
        let cut = Blip::read(&r).and_then(|b| b.file()).expect("unpacks");
        assert_eq!(cut.len(), 10);
        let wmf = blip(0xF01B, 5_000);
        let (r, _) = Record::first(&wmf).expect("whole");
        let file = Blip::read(&r).and_then(|b| b.file()).expect("unpacks");
        assert_eq!(&file[..4], &[0xD7, 0xCD, 0xC6, 0x9A]);
        assert_eq!(
            (u16_at(&file, 10), u16_at(&file, 12)),
            (Some(100), Some(50))
        );
        let sum = (0..11).fold(0, |s, i| s ^ u16_at(&file, 2 * i).unwrap_or(0));
        assert_eq!(sum, 0);
        assert_eq!(file.len(), 22 + 5_000);
    }
}
