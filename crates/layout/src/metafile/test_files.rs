//! Metafiles made by hand, record by record, for the tests of the player and
//! of what the editor does with it.

/// A WMF file being written.
pub struct Wmf(Vec<u8>);

impl Wmf {
    /// With the header that says how large it is: `w` x `h` units.
    pub fn new(w: i16, h: i16) -> Wmf {
        let mut f = Vec::new();
        f.extend_from_slice(&0x9AC6_CDD7u32.to_le_bytes());
        for v in [0, 0, 0, w, h, 1440, 0, 0, 0] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        let mut wmf = Wmf::bare();
        f.append(&mut wmf.0);
        Wmf(f)
    }

    /// Without it.
    pub fn bare() -> Wmf {
        let mut f = Vec::new();
        for v in [1u16, 9, 0x300, 0, 0, 16, 0, 0, 0] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        Wmf(f)
    }

    /// `parameters` as they stand in the file: the call's last one first.
    pub fn call(self, function: u16, parameters: &[i16]) -> Wmf {
        let bytes: Vec<u8> = parameters.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.record(function, &bytes)
    }

    pub fn record(mut self, function: u16, parameters: &[u8]) -> Wmf {
        let words = 3 + parameters.len().div_ceil(2) as u32;
        self.0.extend_from_slice(&words.to_le_bytes());
        self.0.extend_from_slice(&function.to_le_bytes());
        self.0.extend_from_slice(parameters);
        self.0.resize(self.0.len() + parameters.len() % 2, 0);
        self
    }

    /// Make a brush of one colour, or a pen, and select it as object `number`.
    pub fn brush(self, number: i16, [r, g, b]: [u8; 3]) -> Wmf {
        self.record(0x02FC, &[0, 0, r, g, b, 0, 0, 0])
            .call(0x012D, &[number])
    }

    pub fn pen(self, number: i16, width: i16, [r, g, b]: [u8; 3]) -> Wmf {
        let [w0, w1] = width.to_le_bytes();
        self.record(0x02FA, &[0, 0, w0, w1, 0, 0, r, g, b, 0])
            .call(0x012D, &[number])
    }

    /// `TEXTOUT` at `x`, `y`.
    pub fn text(self, bytes: &[u8], x: i16, y: i16) -> Wmf {
        let mut p = (bytes.len() as u16).to_le_bytes().to_vec();
        p.extend_from_slice(bytes);
        p.resize(p.len().next_multiple_of(2), 0);
        p.extend_from_slice(&y.to_le_bytes());
        p.extend_from_slice(&x.to_le_bytes());
        self.record(0x0521, &p)
    }

    /// `CREATEFONTINDIRECT`, selected as object `number`.
    pub fn font(self, number: i16, height: i16, charset: u8, name: &str) -> Wmf {
        let mut p = [0u8; 18].to_vec();
        p[..2].copy_from_slice(&height.to_le_bytes());
        p[8..10].copy_from_slice(&400i16.to_le_bytes());
        p[13] = charset;
        p.extend_from_slice(name.as_bytes());
        p.push(0);
        self.record(0x02FB, &p).call(0x012D, &[number])
    }

    pub fn finish(self) -> Vec<u8> {
        self.call(0, &[]).0
    }
}

/// An EMF file being written.
pub struct Emf(Vec<u8>);

impl Emf {
    /// `w` x `h` pixels of a screen with four pixels a millimetre.
    pub fn new(w: i32, h: i32) -> Emf {
        let mut f = Vec::new();
        for v in [1, 88, 0, 0, w - 1, h - 1, 0, 0, w * 25, h * 25] {
            f.extend_from_slice(&i32::to_le_bytes(v));
        }
        f.extend_from_slice(b" EMF");
        for v in [0x10000, 0, 0, 1, 0, 0, 0, 1000, 800, 250, 200] {
            f.extend_from_slice(&i32::to_le_bytes(v));
        }
        assert_eq!(f.len(), 88);
        Emf(f)
    }

    pub fn call(self, kind: u32, parameters: &[i32]) -> Emf {
        let bytes: Vec<u8> = parameters.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.record(kind, &bytes)
    }

    pub fn record(mut self, kind: u32, parameters: &[u8]) -> Emf {
        let size = 8 + parameters.len().next_multiple_of(4);
        let end = self.0.len() + size;
        self.0.extend_from_slice(&kind.to_le_bytes());
        self.0.extend_from_slice(&(size as u32).to_le_bytes());
        self.0.extend_from_slice(parameters);
        self.0.resize(end, 0);
        self
    }

    /// Make a brush of one colour, or a pen, as object `number`, and select it.
    pub fn brush(self, number: i32, [r, g, b]: [u8; 3]) -> Emf {
        let color = i32::from_le_bytes([r, g, b, 0]);
        self.call(39, &[number, 0, color, 0]).call(37, &[number])
    }

    pub fn pen(self, number: i32, width: i32, [r, g, b]: [u8; 3]) -> Emf {
        let color = i32::from_le_bytes([r, g, b, 0]);
        self.call(38, &[number, 0, width, 0, color])
            .call(37, &[number])
    }

    /// One of the 16-bit records of one figure (`POLYGON16` and its like).
    pub fn points(self, kind: u32, points: &[(i16, i16)]) -> Emf {
        let mut p = vec![0; 16];
        p.extend_from_slice(&(points.len() as u32).to_le_bytes());
        for (x, y) in points {
            p.extend_from_slice(&x.to_le_bytes());
            p.extend_from_slice(&y.to_le_bytes());
        }
        self.record(kind, &p)
    }

    /// `EXTTEXTOUTW` at `x`, `y`; every letter is `step` wide, if said.
    pub fn text(self, text: &str, x: i32, y: i32, options: i32, step: Option<i32>) -> Emf {
        let units: Vec<u16> = text.encode_utf16().collect();
        let bytes = (2 * units.len()).next_multiple_of(4);
        let widths = step.map_or(0, |_| 76 + bytes as i32);
        let n = units.len() as i32;
        let head = [
            0, 0, 0, 0, 1, 0, 0, x, y, n, 76, options, 0, 0, 0, 0, widths,
        ];
        let mut p: Vec<u8> = head.iter().flat_map(|v| v.to_le_bytes()).collect();
        p.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        p.resize(68 + bytes, 0);
        for step in step.iter().cycle().take(units.len()) {
            p.extend_from_slice(&step.to_le_bytes());
        }
        self.record(84, &p)
    }

    /// `STRETCHDIBITS` of a whole bitmap file (its 14 bytes in front left
    /// out), `w` x `h` pixels large.
    pub fn bitmap(self, dib: &[u8], (w, h): (i32, i32), to: [i32; 4], rop: i32) -> Emf {
        let head = 40 + dib::colors(dib);
        let bits = 80 + head as i32;
        let [x, y, cx, cy] = to;
        let len = dib.len() as i32 - head as i32;
        let p = [
            0,
            0,
            0,
            0,
            x,
            y,
            0,
            0,
            w,
            h,
            80,
            head as i32,
            bits,
            len,
            0,
            rop,
            cx,
            cy,
        ];
        let mut p: Vec<u8> = p.iter().flat_map(|v| v.to_le_bytes()).collect();
        p.extend_from_slice(dib);
        self.record(81, &p)
    }

    pub fn finish(self) -> Vec<u8> {
        self.call(14, &[0, 16, 20]).0
    }
}

/// Device-independent bitmaps.
pub mod dib {
    /// The bytes of the colour table of `dib`.
    pub fn colors(dib: &[u8]) -> usize {
        match u16::from_le_bytes([dib[14], dib[15]]) {
            depth @ 1..=8 => 4 << depth,
            _ => 0,
        }
    }

    /// `w` x `h` pixels of `depth` bits, `table` its colours and `rows` its
    /// lines, the lowest first unless `h` is negative.
    pub fn file(
        w: i32,
        h: i32,
        depth: u16,
        packing: u32,
        table: &[[u8; 3]],
        rows: &[u8],
    ) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend_from_slice(&40u32.to_le_bytes());
        f.extend_from_slice(&w.to_le_bytes());
        f.extend_from_slice(&h.to_le_bytes());
        f.extend_from_slice(&1u16.to_le_bytes());
        f.extend_from_slice(&depth.to_le_bytes());
        f.extend_from_slice(&packing.to_le_bytes());
        f.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        f.extend_from_slice(&[0; 16]);
        if depth <= 8 {
            for i in 0..1 << depth {
                let [r, g, b] = table.get(i).copied().unwrap_or([0; 3]);
                f.extend_from_slice(&[b, g, r, 0]);
            }
        }
        f.extend_from_slice(rows);
        f
    }
}
