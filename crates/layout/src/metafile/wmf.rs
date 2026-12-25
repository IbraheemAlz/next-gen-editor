//! Windows metafiles ([MS-WMF]): sixteen-bit records whose parameters stand in
//! the reverse of the call's order.

use super::canvas::{Brush, Canvas, Curve, Font, Line, Object, Pen, Raster, color};
use super::code_pages;
use super::dib::{self, Dib};
use super::{Fields, MAX_OBJECTS, MAX_RECORDS, Metafile};
use crate::boxes::Size;
use std::collections::BTreeSet;

/// The key of the header programs put in front of a file to say how large the
/// picture is (2.3.2.3).
const PLACEABLE: u32 = 0x9AC6_CDD7;

pub(super) fn play(file: &[u8]) -> Option<Metafile> {
    let placeable = Fields(file).u32(0)? == PLACEABLE;
    let start = if placeable { 22 } else { 0 };
    let header = Fields(file.get(start..)?);
    /* In memory or on disk, nine words long, for Windows 1 or 3. */
    if !matches!(
        (header.u16(0)?, header.u16(2)?, header.u16(4)?),
        (1 | 2, 9, 0x100 | 0x300)
    ) {
        return None;
    }
    let mut records = Records {
        file,
        at: start + 18,
        left: MAX_RECORDS,
    };
    /* The window of the calls is mapped onto the whole picture, whatever they
    say of a viewport: whoever plays the file sets that one. */
    let window = if placeable {
        let [l, t, r, b] = Fields(file).shorts(6)?;
        [l, t, r - l, b - t]
    } else {
        let [h, w] = records
            .clone()
            .find(|r| r.function == 0x020C)
            .and_then(|r| r.p.shorts(0))?;
        [0.0, 0.0, w, h]
    };
    let (w, h) = (window[2].abs(), window[3].abs());
    let size = Size {
        width: w as f32,
        height: h as f32,
    };
    let mut canvas = Canvas::new(size, (0.0, 0.0), (1.0, 1.0));
    canvas.state.mode = 8;
    canvas.state.viewport = [0.0, 0.0, w, h];
    canvas.state.window = window;
    let mut objects = Objects::default();
    for record in records.by_ref() {
        /* A record ends where the next begins, and so do its pixels. */
        let known = &file[..record.at + record.p.0.len()];
        play_record(&mut canvas, &mut objects, known, &record);
    }
    canvas.cut_short |= records.left == 0 && records.at < file.len();
    Some(canvas.finish())
}

struct Record<'a> {
    function: u16,
    /// Its parameters, and where they begin in the file.
    p: Fields<'a>,
    at: usize,
}

#[derive(Clone)]
struct Records<'a> {
    file: &'a [u8],
    at: usize,
    left: usize,
}

impl<'a> Iterator for Records<'a> {
    type Item = Record<'a>;

    fn next(&mut self) -> Option<Record<'a>> {
        self.left = self.left.checked_sub(1)?;
        let f = Fields(self.file.get(self.at..)?);
        let size = f.usize(0)?.checked_mul(2)?;
        let function = f.u16(4)?;
        if size < 6 || function == 0 {
            return None;
        }
        let at = self.at + 6;
        self.at = self.at.checked_add(size)?;
        let end = self.at.min(self.file.len());
        Some(Record {
            function,
            p: Fields(self.file.get(at..end)?),
            at,
        })
    }
}

/// The objects a file has made: each takes the first number that is free.
#[derive(Default)]
struct Objects {
    slots: Vec<Option<Object>>,
    /// The numbers that are free again. Issue #1408 — kept, not looked for: a
    /// file may free the first of 65,536 half a million times.
    free: BTreeSet<usize>,
}

impl Objects {
    fn make(&mut self, object: Object) {
        match self.free.pop_first() {
            Some(number) => self.slots[number] = Some(object),
            None if self.slots.len() < MAX_OBJECTS => self.slots.push(Some(object)),
            None => {}
        }
    }

    fn drop(&mut self, number: usize) {
        let slot = self.slots.get_mut(number);
        if slot.and_then(Option::take).is_some() {
            self.free.insert(number);
        }
    }
}

/// `None` where a record is too short for what it says: it does nothing.
fn play_record(c: &mut Canvas, objects: &mut Objects, file: &[u8], r: &Record) -> Option<()> {
    let p = r.p;
    match r.function {
        0x001E => c.save(),
        0x0127 => c.restore(i32::from(p.i16(0)?)),
        0x0102 => c.state.covers = p.u16(0)? != 1,
        0x0104 => c.state.paints = p.u16(0)? != 11,
        0x0106 => c.state.even_odd = p.u16(0)? != 2,
        0x012E => c.state.align = u32::from(p.u16(0)?),
        0x0201 => c.state.back_color = color(p.u32(0)?),
        0x0209 => c.state.text_color = color(p.u32(0)?),
        /* The window. */
        0x020B => {
            let [y, x] = p.shorts(0)?;
            c.state.window[..2].copy_from_slice(&[x, y]);
        }
        0x020C => {
            let [h, w] = p.shorts(0)?;
            c.state.window[2..].copy_from_slice(&[w, h]);
        }
        0x020F => {
            let [y, x] = p.shorts(0)?;
            c.state.window[0] += x;
            c.state.window[1] += y;
        }
        0x0410 => {
            let [y_by, y, x_by, x] = p.shorts(0)?;
            if x_by != 0.0 && y_by != 0.0 {
                c.state.window[2] *= x / x_by;
                c.state.window[3] *= y / y_by;
            }
        }
        /* A region is not kept: what it left out shows. */
        0x012C => c.clip_region(None, false),
        0x0416 => c.clip_to(rect(p, 0)?),
        /* Figures. */
        0x0214 => c.move_to(point(p, 0)?),
        0x0213 => c.lines_to(&[point(p, 0)?]),
        0x0324 | 0x0325 => {
            let points = p.points(2, usize::from(p.u16(0)?), false);
            c.polygons(&[points], r.function == 0x0324);
        }
        0x0538 => {
            let n = usize::from(p.u16(0)?);
            let mut at = 2 + 2 * n;
            let mut figures = Vec::new();
            for i in 0..n {
                let count = usize::from(p.u16(2 + 2 * i)?);
                figures.push(p.points(at, count, false));
                at += 4 * count;
            }
            c.polygons(&figures, true);
        }
        0x041B => c.rectangle(rect(p, 0)?),
        0x0418 => c.ellipse(rect(p, 0)?),
        0x061C => {
            let [h, w] = p.shorts(0)?;
            c.round_rectangle(rect(p, 4)?, (w, h));
        }
        0x0817 | 0x081A | 0x0830 => {
            let kind = match r.function {
                0x0817 => Curve::Arc,
                0x081A => Curve::Pie,
                _ => Curve::Chord,
            };
            c.arc(rect(p, 8)?, point(p, 4)?, point(p, 0)?, kind);
        }
        0x041F => {
            let (x, y) = point(p, 4)?;
            c.fill_with(&[[x, y, x + 1.0, y + 1.0]], color(p.u32(0)?));
        }
        0x061D => raster(c, Raster::of(p.u32(0)?, false), sized(p, 4)?, None),
        /* Text. */
        0x0521 => {
            let count = usize::from(p.u16(0)?);
            let at = point(p, 2 + count.next_multiple_of(2))?;
            write(c, p.bytes(2, count)?, at, None, 0, None);
        }
        0x0A32 => {
            let (count, options) = (usize::from(p.u16(4)?), u32::from(p.u16(6)?));
            let area = if options & 6 != 0 {
                Some(p.shorts(8)?)
            } else {
                None
            };
            let at = if area.is_some() { 16 } else { 8 };
            let widths = Fields(
                p.0.get(at + count.next_multiple_of(2)..)
                    .unwrap_or_default(),
            );
            let advance = (0..count).map(|i| widths.i16(2 * i).map(f64::from)).sum();
            write(c, p.bytes(at, count)?, point(p, 0)?, advance, options, area);
        }
        /* Objects. */
        0x012D => {
            if let Some(Some(object)) = objects.slots.get(usize::from(p.u16(0)?)) {
                c.select(object);
            }
        }
        0x01F0 => objects.drop(usize::from(p.u16(0)?)),
        0x02FA => {
            let (style, width) = (u32::from(p.u16(0)?), f64::from(p.i16(2)?));
            objects.make(Object::Pen(Pen::new(style, width, color(p.u32(6)?))));
        }
        0x02FB => objects.make(Object::Font(font(p)?)),
        0x02FC => {
            let brush = Brush::new(u32::from(p.u16(0)?), color(p.u32(2)?));
            objects.make(Object::Brush(brush));
        }
        0x0142 => {
            let mean = dib::pattern(file, r.at + 4, None, u32::from(p.u16(2)?));
            objects.make(Object::Brush(Brush::Solid(mean)));
        }
        0x01F9 => objects.make(Object::Brush(Brush::Solid(color(0x0080_8080)))),
        0x00F7 | 0x06FF => objects.make(Object::Other),
        /* Bitmaps. */
        0x0940 | 0x0B41 => {
            /* The size of the part of the bitmap, where the call says one. */
            let own = if r.function == 0x0B41 { 4 } else { 0 };
            /* Without a bitmap a word that means nothing is in between. */
            let bitmap = p.0.len() + 6 != 2 * (usize::from(r.function >> 8) + 3);
            let to = 8 + own + if bitmap { 0 } else { 2 };
            let to = sized(p, to)?;
            let how = Raster::of(p.u32(0)?, bitmap);
            let (x, y) = point(p, 4 + own)?;
            let (w, h) = match own {
                0 => (to[2], to[3]),
                _ => point(p, 4)?,
            };
            let dib = Dib::read(file, r.at + 16 + own, None, 0)
                .and_then(|dib| dib.part([x, y, w, h], false));
            raster(c, how, to, dib);
        }
        0x0F43 => {
            let (how, usage) = (Raster::of(p.u32(0)?, true), u32::from(p.u16(4)?));
            let ((w, h), (x, y)) = (point(p, 6)?, point(p, 10)?);
            let dib = Dib::read(file, r.at + 22, None, usage)
                .and_then(|dib| dib.part([x, y, w, h], true));
            raster(c, how, sized(p, 14)?, dib);
        }
        0x0D33 => {
            let (x, y) = point(p, 6)?;
            let to = sized(p, 10)?;
            let dib = Dib::read(file, r.at + 18, None, u32::from(p.u16(0)?))
                .and_then(|dib| dib.part([x, y, to[2], to[3]], true));
            raster(c, Raster::Paint(dib::Look::Plain), to, dib);
        }
        _ => {}
    }
    Some(())
}

/// `y`, `x`.
fn point(p: Fields, at: usize) -> Option<(f64, f64)> {
    p.shorts(at).map(|[y, x]| (x, y))
}

/// `bottom`, `right`, `top`, `left`, as `[left, top, right, bottom]`.
fn rect(p: Fields, at: usize) -> Option<[f64; 4]> {
    p.shorts(at).map(|[b, r, t, l]| [l, t, r, b])
}

/// `height`, `width`, `y`, `x`, as `[x, y, width, height]`.
fn sized(p: Fields, at: usize) -> Option<[f64; 4]> {
    p.shorts(at).map(|[h, w, y, x]| [x, y, w, h])
}

/// What a raster operation does to the rectangle `[x, y, w, h]`.
pub(super) fn raster(c: &mut Canvas, how: Raster, to: [f64; 4], dib: Option<Dib>) {
    let [x, y, w, h] = to;
    let area = [[x, y, x + w, y + h]];
    match (how, dib) {
        (Raster::Paint(look), Some(dib)) => c.bitmap(dib.shown(look), to),
        (Raster::Fill(fill), _) => c.fill_with(&area, fill),
        (Raster::Pattern, _) => c.fill_with_brush(&area, c.brush()),
        _ => {}
    }
}

fn write(
    c: &mut Canvas,
    bytes: &[u8],
    at: (f64, f64),
    advance: Option<f64>,
    options: u32,
    rect: Option<[f64; 4]>,
) {
    c.text(Line {
        text: code_pages::text(bytes, c.state.font.charset),
        at,
        advance,
        options,
        rect,
    });
}

fn font(p: Fields) -> Option<Font> {
    let name = p.0.get(18..)?;
    let name = name.split(|b| *b == 0).next().unwrap_or_default();
    let charset = p.u8(13)?;
    /* The name of a symbol face is made of letters. */
    let of_name = if charset == code_pages::SYMBOL {
        0
    } else {
        charset
    };
    Some(Font {
        height: f64::from(p.i16(0)?),
        turn: f64::from(p.i16(4)?),
        bold: p.i16(8)? >= 600,
        italic: p.u8(10)? != 0,
        underline: p.u8(11)? != 0,
        strike: p.u8(12)? != 0,
        charset,
        family: code_pages::text(name.get(..32).unwrap_or(name), of_name),
    })
}
