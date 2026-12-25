//! Enhanced metafiles ([MS-EMF]): 32-bit records, each with its type, its
//! length and mostly the box of what it paints in front of its parameters.

use super::canvas::{
    BLACK, Brush, Canvas, Color, Curve, Font, Line, Object, Pen, Raster, WHITE, color, then,
};
use super::code_pages;
use super::dib::{self, Dib, Look};
use super::wmf::raster;
use super::{Fields, MAX_OBJECTS, MAX_RECORDS, MAX_SEGMENTS, Metafile};
use crate::boxes::Size;

/// " EMF", 40 bytes into the first record.
pub(super) const SIGNATURE: u32 = 0x464D_4520;

pub(super) fn play(file: &[u8]) -> Option<Metafile> {
    let f = Fields(file);
    if f.u32(0)? != 1 {
        return None;
    }
    let [px_w, px_h, mm_w, mm_h] = f.longs(72)?;
    let per = |px: f64, mm: f64| {
        if px > 0.0 && mm > 0.0 {
            px / mm
        } else {
            96.0 / 25.4
        }
    };
    let per_mm = (per(px_w, mm_w), per(px_h, mm_h));
    /* The frame says what of the page the picture is, in 0.01 mm; the bounds,
    in pixels, what is painted. */
    let frame: [f64; 4] = f.longs(24)?;
    let [l, t, r, b] = if frame[0] < frame[2] && frame[1] < frame[3] {
        let (x, y) = (per_mm.0 / 100.0, per_mm.1 / 100.0);
        [frame[0] * x, frame[1] * y, frame[2] * x, frame[3] * y]
    } else {
        let [l, t, r, b] = f.longs(8)?;
        [l, t, r + 1.0, b + 1.0]
    };
    let size = Size {
        width: (r - l) as f32,
        height: (b - t) as f32,
    };
    let mut canvas = Canvas::new(size, (l, t), per_mm);
    let mut objects: Vec<Option<Object>> = Vec::new();
    let mut at = f.usize(4)?;
    let mut records = 0;
    while let Some(rest) = file.get(at..) {
        let (Some(kind), Some(size)) = (Fields(rest).u32(0), Fields(rest).usize(4)) else {
            break;
        };
        if kind == 14 || size < 8 {
            break;
        }
        records += 1;
        if records > MAX_RECORDS {
            canvas.cut_short = true;
            break;
        }
        let here = size.min(rest.len());
        let record = Record {
            kind,
            p: Fields(&rest[..here]),
            at,
        };
        /* A record ends where the next begins, and so do its pixels. */
        play_record(&mut canvas, &mut objects, &file[..at + here], &record);
        let Some(next) = at.checked_add(size) else {
            break;
        };
        at = next;
    }
    Some(canvas.finish())
}

struct Record<'a> {
    kind: u32,
    /// The whole record, and where it begins in the file.
    p: Fields<'a>,
    at: usize,
}

/// `None` where a record is too short for what it says: it does nothing.
fn play_record(
    c: &mut Canvas,
    objects: &mut Vec<Option<Object>>,
    file: &[u8],
    r: &Record,
) -> Option<()> {
    let p = r.p;
    let pair = |at: usize| p.longs(at).map(|[x, y]| (x, y));
    match r.kind {
        /* Figures of many points, in four bytes a coordinate or in two. */
        2..=6 | 85..=89 => {
            let wide = r.kind < 85;
            let points = p.points(28, p.usize(24)?, wide);
            match if wide { r.kind } else { r.kind - 83 } {
                2 => c.beziers(&points, false),
                3 => c.polygons(&[points], true),
                4 => c.polygons(&[points], false),
                5 => c.beziers(&points, true),
                _ => c.lines_to(&points),
            }
        }
        7 | 8 | 90 | 91 => {
            let wide = r.kind < 90;
            let n = p.usize(24)?.min(MAX_SEGMENTS);
            let mut at = 32 + 4 * n;
            let mut figures = Vec::new();
            for i in 0..n {
                let count = p.usize(32 + 4 * i)?;
                let points = p.points(at, count, wide);
                at += points.len() * if wide { 8 } else { 4 };
                figures.push(points);
            }
            c.polygons(&figures, matches!(r.kind, 8 | 91));
        }
        56 | 92 => {
            let (wide, count) = (r.kind == 56, p.usize(24)?);
            let points = p.points(28, count, wide);
            let types = 28 + points.len() * if wide { 8 } else { 4 };
            c.mixed(&points, p.0.get(types..)?);
        }
        /* The map. */
        9 => c.state.window[2..].copy_from_slice(&p.longs::<2>(8)?),
        10 => c.state.window[..2].copy_from_slice(&p.longs::<2>(8)?),
        11 => c.state.viewport[2..].copy_from_slice(&p.longs::<2>(8)?),
        12 => c.state.viewport[..2].copy_from_slice(&p.longs::<2>(8)?),
        17 => c.state.mode = p.u32(8)?,
        31 | 32 => {
            let [x, x_by, y, y_by] = p.longs(8)?;
            let extent = if r.kind == 31 {
                &mut c.state.viewport
            } else {
                &mut c.state.window
            };
            if x_by != 0.0 && y_by != 0.0 {
                extent[2] *= x / x_by;
                extent[3] *= y / y_by;
            }
        }
        35 | 36 => {
            let mut map = super::canvas::UNMOVED;
            let mode = if r.kind == 35 { 4 } else { p.u32(32)? };
            if mode != 1 {
                for (i, v) in map.iter_mut().enumerate() {
                    *v = p.f32(8 + 4 * i)?;
                }
            }
            c.state.world = match mode {
                2 => then(map, c.state.world),
                3 => then(c.state.world, map),
                _ => map,
            };
        }
        /* What is set. */
        18 => c.state.covers = p.u32(8)? != 1,
        19 => c.state.even_odd = p.u32(8)? != 2,
        20 => c.state.paints = p.u32(8)? != 11,
        22 => c.state.align = p.u32(8)?,
        24 => c.state.text_color = color(p.u32(8)?),
        25 => c.state.back_color = color(p.u32(8)?),
        57 => c.state.clockwise = p.u32(8)? == 2,
        33 => c.save(),
        34 => c.restore(p.i32(8)?),
        /* Clipping. */
        30 => c.clip_to(p.longs(8)?),
        67 => c.clip_to_path(p.u32(8)? == 1),
        75 => {
            let (len, mode) = (p.usize(8)?, p.u32(12)?);
            match mode {
                1 | 5 => {
                    let region = if len >= 32 { p.longs(32) } else { None };
                    c.clip_region(region, mode == 1);
                }
                /* More than there was, or with holes: all of it shows. */
                _ => c.clip_region(None, false),
            }
        }
        /* Figures. */
        27 => c.move_to(pair(8)?),
        54 => c.lines_to(&[pair(8)?]),
        41 => {
            let radius = f64::from(p.u32(16)?);
            c.angle_arc(pair(8)?, radius, p.f32(20)?, p.f32(24)?);
        }
        42 => c.ellipse(p.longs(8)?),
        43 => c.rectangle(p.longs(8)?),
        44 => c.round_rectangle(p.longs(8)?, pair(24)?),
        45 => c.arc(p.longs(8)?, pair(24)?, pair(32)?, Curve::Arc),
        46 => c.arc(p.longs(8)?, pair(24)?, pair(32)?, Curve::Chord),
        47 => c.arc(p.longs(8)?, pair(24)?, pair(32)?, Curve::Pie),
        55 => c.arc_to(p.longs(8)?, pair(24)?, pair(32)?),
        15 => {
            let [x, y] = p.longs(8)?;
            c.fill_with(&[[x, y, x + 1.0, y + 1.0]], color(p.u32(16)?));
        }
        59 => c.begin_path(),
        60 => c.end_path(),
        61 => c.close_figure(),
        68 => c.drop_path(),
        62 => c.paint_path(true, false),
        63 => c.paint_path(true, true),
        64 => c.paint_path(false, true),
        71 | 74 => {
            let brush = match r.kind {
                71 => match object(objects, p.u32(28)?) {
                    Some(Object::Brush(brush)) => brush,
                    _ => Brush::Hollow,
                },
                _ => c.brush(),
            };
            let rects = region(Fields(p.0.get(if r.kind == 71 { 32 } else { 28 }..)?))?;
            c.fill_with_brush(&rects, brush);
        }
        118 => gradient(c, p)?,
        /* Objects. */
        37 => {
            if let Some(object) = object(objects, p.u32(8)?) {
                c.select(&object);
            }
        }
        38 => {
            let (style, width) = (p.u32(12)?, f64::from(p.i32(16)?));
            let pen = Pen::new(style, width, color(p.u32(24)?));
            keep(objects, p, Object::Pen(pen));
        }
        39 => {
            let brush = Brush::new(p.u32(12)?, color(p.u32(16)?));
            keep(objects, p, Object::Brush(brush));
        }
        40 => {
            if let Some(slot) = objects.get_mut(p.usize(8)?) {
                *slot = None;
            }
        }
        82 => keep(objects, p, Object::Font(font(p)?)),
        93 | 94 => {
            let (head, bits) = (r.at.checked_add(p.usize(16)?)?, p.usize(24)?);
            let mean = dib::pattern(file, head, r.at.checked_add(bits), p.u32(12)?);
            keep(objects, p, Object::Brush(Brush::Solid(mean)));
        }
        95 => {
            /* A pen that draws with a hollow brush draws nothing. */
            let style = if p.u32(36)? == 1 { 5 } else { p.u32(28)? };
            let pen = Pen::new(style, f64::from(p.u32(32)?), color(p.u32(40)?));
            keep(objects, p, Object::Pen(pen));
        }
        /* Bitmaps. */
        76 | 77 | 114 | 116 => {
            let [x, y, w, h] = p.longs(24)?;
            let (code, there) = (p.u32(40)?, p.u32(88)? != 0);
            let how = match r.kind {
                114 => {
                    let [_, _, whole, format] = code.to_le_bytes();
                    let own = format & 1 != 0;
                    Raster::Paint(Look::Mixed { whole, own })
                }
                116 => {
                    let [r, g, b, _] = color(code);
                    Raster::Paint(Look::Without([r, g, b]))
                }
                _ => Raster::of(code, there),
            };
            let [from_x, from_y] = p.longs(44)?;
            let [cx, cy] = if r.kind == 76 { [w, h] } else { p.longs(100)? };
            let dib = bitmap(file, r, 84, p.u32(80)?)
                .and_then(|dib| dib.part([from_x, from_y, cx, cy], false));
            raster(c, how, [x, y, w, h], dib);
        }
        80 | 81 => {
            let [x, y, from_x, from_y] = p.longs(24)?;
            let [cx, cy] = p.longs(40)?;
            let (how, [w, h]) = if r.kind == 81 {
                (Raster::of(p.u32(68)?, true), p.longs(72)?)
            } else {
                (Raster::Paint(Look::Plain), [cx, cy])
            };
            let dib = bitmap(file, r, 48, p.u32(64)?)
                .and_then(|dib| dib.part([from_x, from_y, cx, cy], true));
            raster(c, how, [x, y, w, h], dib);
        }
        /* Text. */
        83 | 84 => {
            let (count, options) = (p.usize(44)?, p.u32(52)?);
            let (text, widths) = (p.usize(48)?, p.usize(72)?);
            let text = if r.kind == 84 {
                utf16(p.bytes(text, count.checked_mul(2)?)?)
            } else {
                code_pages::text(p.bytes(text, count)?, c.state.font.charset)
            };
            /* With both directions the numbers come in pairs. */
            let step = if options & 0x2000 != 0 { 8 } else { 4 };
            let widths = Fields(p.0.get(widths..).unwrap_or_default());
            let advance = (0..count)
                .map(|i| widths.i32(step * i).map(f64::from))
                .sum::<Option<f64>>();
            c.text(Line {
                text,
                at: pair(36)?,
                advance,
                options,
                rect: p.longs(56),
            });
        }
        108 => {
            let (count, options) = (p.usize(16)?, p.u32(20)?);
            let (rect, at) = if options & 0x100 == 0 {
                (p.longs(36), 52)
            } else {
                (None, 36)
            };
            let text = if options & 0x200 != 0 {
                p.bytes(at, count)?.iter().map(|b| char::from(*b)).collect()
            } else {
                utf16(p.bytes(at, count.checked_mul(2)?)?)
            };
            c.text(Line {
                text,
                at: pair(8)?,
                advance: None,
                options,
                rect,
            });
        }
        _ => {}
    }
    Some(())
}

/// Object `number`: one the file made, or one Windows always has
/// ([MS-EMF] 2.1.31).
fn object(objects: &[Option<Object>], number: u32) -> Option<Object> {
    let grey = |v: u8| Object::Brush(Brush::Solid([v, v, v, 255]));
    let line = |color: Color| Object::Pen(Pen::new(0, 0.0, color));
    Some(match number {
        0x8000_0000 => grey(0xFF),
        0x8000_0001 => grey(0xC0),
        0x8000_0002 => grey(0x80),
        0x8000_0003 => grey(0x40),
        0x8000_0004 => grey(0),
        0x8000_0005 => Object::Brush(Brush::Hollow),
        0x8000_0006 => line(WHITE),
        0x8000_0007 => line(BLACK),
        0x8000_0008 => Object::Pen(None),
        0x8000_000A..=0x8000_0011 => Object::Font(Font::default()),
        _ => return objects.get(number as usize)?.clone(),
    })
}

/// Object number `p[8]` is `made` from now on.
fn keep(objects: &mut Vec<Option<Object>>, p: Fields, made: Object) {
    if let Some(number) = p.usize(8).filter(|n| *n < MAX_OBJECTS) {
        if objects.len() <= number {
            objects.resize(number + 1, None);
        }
        objects[number] = Some(made);
    }
}

/// The bitmap of a record: where its header and its pixels are from the
/// record's start, `at` and 8 bytes on.
fn bitmap(file: &[u8], r: &Record, at: usize, usage: u32) -> Option<Dib> {
    let (head, bits) = (r.p.usize(at)?, r.p.usize(at + 8)?);
    if head == 0 {
        return None;
    }
    let bits = r.at.checked_add(bits)?;
    Dib::read(file, r.at.checked_add(head)?, Some(bits), usage)
}

/// The rectangles of a region ([MS-EMF] 2.2.24).
fn region(p: Fields) -> Option<Vec<[f64; 4]>> {
    let there = p.0.len().saturating_sub(32) / 16;
    let count = p.usize(8)?.min(there).min(MAX_SEGMENTS / 5);
    (0..count).map(|i| p.longs(32 + 16 * i)).collect()
}

fn gradient(c: &mut Canvas, p: Fields) -> Option<()> {
    let (corners, count, mode) = (p.usize(24)?, p.usize(28)?, p.u32(32)?);
    let corner = |i: usize| {
        let i = p.usize(i).filter(|i| *i < corners)?;
        let at = 36usize.checked_add(i.checked_mul(16)?)?;
        let [x, y] = p.longs(at)?;
        /* Each channel has sixteen bits, the upper eight are the colour. */
        let v = |i: usize| p.u8(at + 9 + 2 * i);
        Some(((x, y), [v(0)?, v(1)?, v(2)?, 255u8]))
    };
    let first = 36usize.checked_add(corners.checked_mul(16)?)?;
    let size = if mode == 2 { 12 } else { 8 };
    for i in 0..count.min(p.0.len() / size) {
        let at = first.checked_add(i * size)?;
        let (((ax, ay), a), ((bx, by), b)) = (corner(at)?, corner(at + 4)?);
        if mode == 2 {
            let (third, d) = corner(at + 8)?;
            let mean = |i: usize| ((u16::from(a[i]) + u16::from(b[i]) + u16::from(d[i])) / 3) as u8;
            let fill = [mean(0), mean(1), mean(2), 255];
            c.triangle([(ax, ay), (bx, by), third], fill);
        } else {
            c.gradient([ax, ay, bx, by], a, b, mode == 1);
        }
    }
    Some(())
}

fn utf16(bytes: &[u8]) -> String {
    let units = bytes
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .filter(|u| *u != 0);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn font(p: Fields) -> Option<Font> {
    let name = p.bytes(40, 64)?;
    let end = name.chunks_exact(2).position(|u| u == [0, 0]);
    Some(Font {
        height: f64::from(p.i32(12)?),
        turn: f64::from(p.i32(20)?),
        bold: p.i32(28)? >= 600,
        italic: p.u8(32)? != 0,
        underline: p.u8(33)? != 0,
        strike: p.u8(34)? != 0,
        charset: p.u8(35)?,
        family: utf16(&name[..end.map_or(64, |n| 2 * n)]),
    })
}
