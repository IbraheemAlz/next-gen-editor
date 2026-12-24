//! Pictures and shapes for the test writer ([MS-ODRAW] 2.2; [MS-DOC] 2.9.192
//! `PICFAndOfficeArtData`, 2.9.253 `Spa`, 2.9.172 `OfficeArtContent`).

/// A record of the drawing layer; `version` 0xF for one that holds records.
pub fn record(version: u16, instance: u16, kind: u16, body: &[u8]) -> Vec<u8> {
    let mut b = (version | instance << 4).to_le_bytes().to_vec();
    b.extend(kind.to_le_bytes());
    b.extend((body.len() as u32).to_le_bytes());
    b.extend(body);
    b
}

fn container(kind: u16, records: &[Vec<u8>]) -> Vec<u8> {
    record(0xF, 0, kind, &records.concat())
}

/// `file` as a picture of the drawing layer: 0xF01E a PNG, 0xF01D a JPEG.
pub fn picture(kind: u16, file: &[u8]) -> Vec<u8> {
    let instance = if kind == 0xF01D { 0x46A } else { 0x6E0 };
    record(0, instance, kind, &[&[7; 16][..], &[0xFF], file].concat())
}

/// A shape: its properties, and where it stands when it is beside the text.
#[derive(Debug, Clone, Default)]
pub struct ShapeSpec {
    pub id: u32,
    /// `FSP`'s flags (0x40 mirrored, 0x80 upside down).
    pub flags: u32,
    /// `(id, value)`.
    pub props: Vec<(u16, i32)>,
    /// Properties that are text.
    pub texts: Vec<(u16, String)>,
    /// The character that anchors it, counted in its part.
    pub cp: u32,
    /// Left, top, right, bottom in twips.
    pub rect: [i32; 4],
    /// `Spa`'s flags: what it is placed from and how the text wraps.
    pub place: u16,
}

impl ShapeSpec {
    fn bytes(&self) -> Vec<u8> {
        let fsp = [self.id.to_le_bytes(), self.flags.to_le_bytes()].concat();
        let (mut table, mut behind) = (Vec::new(), Vec::new());
        for (id, value) in &self.props {
            table.extend(id.to_le_bytes());
            table.extend(value.to_le_bytes());
        }
        for (id, text) in &self.texts {
            let units = text.encode_utf16().chain([0]);
            let data: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
            table.extend((id | 0xC000).to_le_bytes());
            table.extend((data.len() as i32).to_le_bytes());
            behind.extend(data);
        }
        table.extend(behind);
        let count = (self.props.len() + self.texts.len()) as u16;
        container(
            0xF004,
            &[
                record(2, 75, 0xF00A, &fsp),
                record(3, count, 0xF00B, &table),
            ],
        )
    }
}

/// A picture in the line of the text as the Data stream holds it: `goal` its
/// size in twips, `scale` how much of it is shown in thousandths.
pub fn inline_picture(
    goal: (i16, i16),
    scale: (u16, u16),
    shape: &ShapeSpec,
    picture: &[u8],
) -> Vec<u8> {
    let mut b = vec![0; 0x44];
    (b[4], b[6]) = (0x44, 0x64);
    for (at, v) in [
        (28, goal.0 as u16),
        (30, goal.1 as u16),
        (32, scale.0),
        (34, scale.1),
    ] {
        b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    b.extend(shape.bytes());
    b.extend(picture);
    let lcb = b.len() as u32;
    b[..4].copy_from_slice(&lcb.to_le_bytes());
    b
}

/// The drawing layers of a document.
#[derive(Debug, Clone, Default)]
pub struct DrawingsSpec {
    /// The pictures of the store ([`picture`]), in the store itself or, when
    /// `delayed`, in the WordDocument stream.
    pub store: Vec<Vec<u8>>,
    pub shapes: Vec<ShapeSpec>,
    pub header_shapes: Vec<ShapeSpec>,
}

impl DrawingsSpec {
    /// `OfficeArtContent`.
    pub(super) fn content(&self) -> Vec<u8> {
        if self.shapes.is_empty() && self.header_shapes.is_empty() {
            return Vec::new();
        }
        let entry = |picture: &Vec<u8>| {
            let mut fbse = vec![0; 36];
            fbse.extend(picture);
            record(2, 6, 0xF007, &fbse)
        };
        let store: Vec<_> = self.store.iter().map(entry).collect();
        let mut b = container(0xF000, &[container(0xF001, &store)]);
        for (which, shapes) in [&self.shapes, &self.header_shapes].into_iter().enumerate() {
            let all: Vec<_> = [ShapeSpec::default()]
                .iter()
                .chain(shapes)
                .map(ShapeSpec::bytes)
                .collect();
            b.push(which as u8);
            b.extend(container(0xF002, &[container(0xF003, &all)]));
        }
        b
    }

    /// `PlcfSpa` of `shapes`, whose part ends at `end`.
    pub(super) fn places(shapes: &[ShapeSpec], end: u32) -> Vec<u8> {
        if shapes.is_empty() {
            return Vec::new();
        }
        let cps: Vec<u32> = shapes.iter().map(|s| s.cp).chain([end]).collect();
        let spa = |s: &ShapeSpec| {
            let mut b = s.id.to_le_bytes().to_vec();
            b.extend(s.rect.iter().flat_map(|v| v.to_le_bytes()));
            b.extend(s.place.to_le_bytes());
            b.extend([0; 4]);
            b
        };
        super::stories::plc(&cps, shapes.iter().map(spa))
    }
}
