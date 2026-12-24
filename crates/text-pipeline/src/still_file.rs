//! Issue #1329 — one style of a variable font as a font file of its own, for a
//! reader that knows no axes: a PDF.
//!
//! A TrueType file (OpenType `glyf`, `loca`, `hmtx`) with the outlines, widths
//! and measures of the place where the face stands. The glyph ids are those of
//! the font. Outlines made of cubic curves (`CFF2`) become quadratic ones.

use crate::fonts::{LoadedFont, OutlineCmd};
use crate::instance::moved_metric;
use rustybuzz::ttf_parser::{GlyphId, Tag};
use std::collections::BTreeSet;

/// A point of an outline, in font units, and whether the line goes through it.
type Point = ([f32; 2], bool);

impl LoadedFont {
    /// Whether a reader that knows no axes finds this very style in
    /// [`Self::data`].
    pub fn stands_in_its_file(&self) -> bool {
        let raw = self.face_rustybuzz().raw_face();
        self.coords().is_empty() && raw.table(Tag::from_bytes(b"CFF2")).is_none()
    }

    /// Whether any of its first glyphs is drawn: a file may name outlines that
    /// nobody can read.
    pub fn draws_letters(&self) -> bool {
        let drawn = |glyph| self.outline_at(glyph, 0.0).is_ok_and(|o| !o.is_empty());
        (0..self.face_rustybuzz().number_of_glyphs().min(256)).any(drawn)
    }

    /// The font file of the style the face stands in, with the outlines of
    /// `glyphs` (of all without a list); the others are empty. `None` when a
    /// table every font has is missing.
    pub fn still_file(&self, glyphs: Option<&BTreeSet<u16>>) -> Option<Vec<u8>> {
        let face = self.face_rustybuzz();
        let table = |tag: &[u8; 4]| face.raw_face().table(Tag::from_bytes(tag));
        let count = face.number_of_glyphs();
        let mut all = Outlines::default();
        let mut metrics = Vec::with_capacity(usize::from(count) * 4);
        let mut widest = 0;
        all.places.push(0);
        for glyph in 0..count {
            let drawn = glyphs.is_none_or(|glyphs| glyphs.contains(&glyph));
            let outline = drawn.then(|| self.outline_at(glyph, 0.0).ok()).flatten();
            let left = all.push(&contours(&outline.unwrap_or_default()));
            let advance = face.glyph_hor_advance(GlyphId(glyph)).unwrap_or(0);
            widest = widest.max(advance);
            metrics.extend(advance.to_be_bytes());
            metrics.extend(left.to_be_bytes());
        }

        let mut head = table(b"head")?.get(..54)?.to_vec();
        for (i, edge) in all.edges(&head).into_iter().enumerate() {
            put(&mut head, 36 + 2 * i, edge as u16);
        }
        /* `macStyle`, and places in `loca` of 32 bits. */
        put(
            &mut head,
            44,
            u16::from(self.is_bold()) | u16::from(self.is_italic()) << 1,
        );
        put(&mut head, 50, 1);
        let mut hhea = table(b"hhea")?.get(..36)?.to_vec();
        for (at, tag) in [(4, b"hasc"), (6, b"hdsc"), (8, b"hlgp")] {
            gain(&mut hhea, at, moved_metric(face, tag));
        }
        put(&mut hhea, 10, widest);
        put(&mut hhea, 34, count);
        let mut maxp = vec![0; 32];
        maxp[1] = 1;
        for (at, value) in [(4, count), (6, all.points), (8, all.contours), (14, 2)] {
            put(&mut maxp, at, value);
        }
        /* No names of glyphs. */
        let post = table(b"post").and_then(|t| t.get(..32));
        let mut post = post.map_or_else(|| vec![0; 32], <[u8]>::to_vec);
        post[..4].copy_from_slice(&[0, 3, 0, 0]);
        if self.place.slant != 0.0 {
            let degrees = (self.place.slant * 65536.0).round() as i32;
            post[4..8].copy_from_slice(&degrees.to_be_bytes());
        }
        let os2 = table(b"OS/2").map(|table| {
            let mut os2 = table.to_vec();
            put(&mut os2, 4, self.weight());
            for (at, tag) in [
                (68, b"hasc"),
                (70, b"hdsc"),
                (72, b"hlgp"),
                (74, b"hcla"),
                (76, b"hcld"),
                (86, b"xhgt"),
                (88, b"cpht"),
            ] {
                gain(&mut os2, at, moved_metric(face, tag));
            }
            /* `fsSelection`: italic, bold, regular; oblique goes. */
            let style = match (self.is_bold(), self.is_italic()) {
                (false, false) => 0x40,
                (bold, italic) => u16::from(italic) | u16::from(bold) << 5,
            };
            let kept = get(&os2, 62).unwrap_or(0) & !0x0261;
            put(&mut os2, 62, kept | style);
            os2
        });

        let copied = |tag: &[u8; 4]| table(tag).map(<[u8]>::to_vec);
        let tables = [
            (*b"OS/2", os2),
            (*b"cmap", copied(b"cmap")),
            (*b"glyf", Some(all.file)),
            (*b"head", Some(head)),
            (*b"hhea", Some(hhea)),
            (*b"hmtx", Some(metrics)),
            (
                *b"loca",
                Some(all.places.into_iter().flat_map(u32::to_be_bytes).collect()),
            ),
            (*b"maxp", Some(maxp)),
            (*b"name", copied(b"name")),
            (*b"post", Some(post)),
        ];
        let tables = tables
            .into_iter()
            .filter_map(|(tag, table)| Some((tag, table?)));
        font_file(tables.collect())
    }
}

/// The table `glyf` as it grows.
#[derive(Default)]
struct Outlines {
    file: Vec<u8>,
    /// Where each glyph starts, and the last one ends.
    places: Vec<u32>,
    /// The most points and contours of one glyph.
    points: u16,
    contours: u16,
    /// What all glyphs lie in: left, bottom, right, top.
    lies_in: Option<[i16; 4]>,
}

impl Outlines {
    /// One more glyph, drawn by `contours`; gives back its left edge.
    fn push(&mut self, contours: &[Vec<Point>]) -> i16 {
        let edges = self.written(contours);
        self.file.resize(self.file.len().next_multiple_of(4), 0);
        self.places.push(self.file.len() as u32);
        let Some(edges) = edges else {
            return 0;
        };
        let all = self.lies_in.get_or_insert(edges);
        *all = [
            all[0].min(edges[0]),
            all[1].min(edges[1]),
            all[2].max(edges[2]),
            all[3].max(edges[3]),
        ];
        edges[0]
    }

    /// The glyph behind the others, and its box; `None` for one that draws
    /// nothing, or more than a glyph can hold.
    fn written(&mut self, contours: &[Vec<Point>]) -> Option<[i16; 4]> {
        let count = i16::try_from(contours.len()).ok().filter(|&n| n > 0)?;
        let mut ends = Vec::with_capacity(contours.len());
        let mut points = 0_u16;
        for contour in contours {
            points = points.checked_add(u16::try_from(contour.len()).ok()?)?;
            ends.push(points.checked_sub(1)?);
        }
        let mut edges = [i16::MAX, i16::MAX, i16::MIN, i16::MIN];
        /* From point to point; what a glyph cannot say is cut. */
        let units = |v: f32| v.round().clamp(-32768.0, 32767.0) as i32;
        let (mut flags, mut rights, mut ups) = (Vec::new(), Vec::new(), Vec::new());
        let mut at = [0_i32; 2];
        for &([x, y], on) in contours.iter().flatten() {
            /* The first says that contours may lie over one another. */
            let mut flag = u8::from(on) | u8::from(flags.is_empty()) << 6;
            for (axis, (value, way)) in [(x, &mut rights), (y, &mut ups)].into_iter().enumerate() {
                let by = (units(value) - at[axis]).clamp(-32768, 32767);
                at[axis] += by;
                let (short, same) = (2 << axis, 16 << axis);
                match by {
                    0 => flag |= same,
                    -255..=255 => {
                        flag |= short | if by > 0 { same } else { 0 };
                        way.push(by.unsigned_abs() as u8);
                    }
                    _ => way.extend((by as i16).to_be_bytes()),
                }
                let place = at[axis].clamp(-32768, 32767) as i16;
                edges[axis] = edges[axis].min(place);
                edges[axis + 2] = edges[axis + 2].max(place);
            }
            flags.push(flag);
        }
        self.points = self.points.max(points);
        self.contours = self.contours.max(count as u16);
        self.file.extend(count.to_be_bytes());
        self.file
            .extend(edges.into_iter().flat_map(i16::to_be_bytes));
        self.file
            .extend(ends.into_iter().flat_map(u16::to_be_bytes));
        /* No instructions. */
        self.file.extend([0, 0]);
        self.file.extend(flags);
        self.file.extend(rights);
        self.file.extend(ups);
        Some(edges)
    }

    /// The box of the font: the one `head` has, and all that lies out of it.
    fn edges(&self, head: &[u8]) -> [i16; 4] {
        let old = |i: usize| get(head, 36 + 2 * i).unwrap_or(0) as i16;
        let old = [old(0), old(1), old(2), old(3)];
        let new = self.lies_in.unwrap_or(old);
        [
            old[0].min(new[0]),
            old[1].min(new[1]),
            old[2].max(new[2]),
            old[3].max(new[3]),
        ]
    }
}

/// The contours of an outline as `glyf` has them: a point in the middle between
/// two the line does not go through is left out.
fn contours(outline: &[OutlineCmd]) -> Vec<Vec<Point>> {
    let mut all: Vec<Vec<Point>> = Vec::new();
    for command in outline {
        if let OutlineCmd::MoveTo(to) = command {
            all.push(vec![(*to, true)]);
            continue;
        }
        let Some(contour) = all.last_mut() else {
            continue;
        };
        match *command {
            OutlineCmd::LineTo(to) => contour.push((to, true)),
            OutlineCmd::QuadTo(by, to) => contour.extend([(by, false), (to, true)]),
            OutlineCmd::CurveTo(a, b, to) => {
                let from = contour.last().map_or(to, |point| point.0);
                quadratic([from, a, b, to], contour);
            }
            OutlineCmd::MoveTo(_) | OutlineCmd::Close => {}
        }
    }
    for contour in &mut all {
        if contour.len() > 1 && contour.first() == contour.last() {
            contour.pop();
        }
        let count = contour.len();
        let implied = |i: usize| {
            let (before, after) = (contour[(i + count - 1) % count], contour[(i + 1) % count]);
            let half = |axis: usize| (before.0[axis] + after.0[axis]) / 2.0;
            let (at, on) = contour[i];
            on && !before.1 && !after.1 && at == [half(0), half(1)]
        };
        let keep: Vec<bool> = (0..count).map(|i| !implied(i)).collect();
        let mut keep = keep.into_iter();
        contour.retain(|_| keep.next().unwrap_or(true));
    }
    /* Two points enclose nothing. */
    all.retain(|contour| contour.len() > 2);
    all
}

/// The cubic curve `c` as quadratic ones, nowhere further from it than half a
/// unit: the cubic part of a curve is a third-order difference of its points,
/// and is an eighth of it in each half.
fn quadratic(c: [[f32; 2]; 4], contour: &mut Vec<Point>) {
    let cubic = |axis: usize| c[3][axis] - 3.0 * c[2][axis] + 3.0 * c[1][axis] - c[0][axis];
    /* At most √3/36 of that lies between the two. */
    let far = cubic(0).hypot(cubic(1)) * 0.0481;
    let pieces = (far / 0.5).cbrt().ceil().clamp(1.0, 16.0) as usize;
    let at = |t: f32| {
        let u = 1.0 - t;
        let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        [0, 1].map(|axis| (0..4).map(|i| weights[i] * c[i][axis]).sum::<f32>())
    };
    let slope = |t: f32| {
        let u = 1.0 - t;
        let weights = [u * u, 2.0 * u * t, t * t];
        [0, 1].map(|axis| {
            let steps = (0..3).map(|i| weights[i] * (c[i + 1][axis] - c[i][axis]));
            3.0 * steps.sum::<f32>()
        })
    };
    let wide = 1.0 / pieces as f32;
    for i in 0..pieces {
        let (from, to) = (i as f32 * wide, (i + 1) as f32 * wide);
        let end = if i + 1 == pieces { c[3] } else { at(to) };
        /* Where the curve heads at either end, the two halfway to each other. */
        let (a, b, leaves, comes) = (at(from), at(to), slope(from), slope(to));
        let by = [0, 1]
            .map(|axis| (a[axis] + b[axis]) / 2.0 + (leaves[axis] - comes[axis]) * wide / 4.0);
        contour.extend([(by, false), (end, true)]);
    }
}

/// A font file of `tables`, which stand in the order of their names.
pub(crate) fn font_file(tables: Vec<([u8; 4], Vec<u8>)>) -> Option<Vec<u8>> {
    let count = u16::try_from(tables.len()).ok().filter(|&n| n > 0)?;
    let halvings = count.ilog2();
    let range = 16_u16 << halvings;
    let mut file = vec![0, 1, 0, 0];
    for value in [count, range, halvings as u16, count * 16 - range] {
        file.extend(value.to_be_bytes());
    }
    let mut at = 12 + 16 * tables.len();
    for (tag, table) in &tables {
        let sum = table.chunks(4).fold(0_u32, |sum, chunk| {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sum.wrapping_add(u32::from_be_bytes(word))
        });
        file.extend(tag);
        file.extend(sum.to_be_bytes());
        file.extend(u32::try_from(at).ok()?.to_be_bytes());
        file.extend(u32::try_from(table.len()).ok()?.to_be_bytes());
        at += table.len().next_multiple_of(4);
    }
    for (_, table) in &tables {
        file.extend(table);
        file.resize(file.len().next_multiple_of(4), 0);
    }
    Some(file)
}

fn get(table: &[u8], at: usize) -> Option<u16> {
    let bytes = table.get(at..at + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

/// `value` at `at`, where the table is that long.
fn put(table: &mut [u8], at: usize, value: u16) {
    if let Some(place) = table.get_mut(at..at + 2) {
        place.copy_from_slice(&value.to_be_bytes());
    }
}

/// The number at `at` with `more`.
fn gain(table: &mut [u8], at: usize, more: i32) {
    if more != 0
        && let Some(old) = get(table, at)
    {
        /* `usWinAscent` and `usWinDescent` have no sign; both kinds count alike. */
        put(table, at, old.wrapping_add(more as u16));
    }
}

#[cfg(test)]
#[path = "still_file_tests.rs"]
mod tests;
