//! What stands beside the text of a generated `.doc` (issue #583): notes,
//! comments, shapes, pictures, headers, lists, bookmarks, form fields, the
//! document's properties and formatting of every kind, each whole and well
//! placed but with values of the input's choosing. The byte overwrites of
//! [`super::spliced`] then damage them.

use arbitrary::Unstructured;
use format_doc::test_builder::art::{DrawingsSpec, ShapeSpec, array, inline_picture, picture};
use format_doc::test_builder::forms::{First, data, field};
use format_doc::test_builder::lists::{LevelSpec, ListsSpec};
use format_doc::test_builder::stories::{BookmarkSpec, CommentSpec, NoteSpec};
use format_doc::test_builder::{DocSpec, Encoding, Para, PieceSpec, Run, prm1, run, sprm};

/// What the input has not used yet; zeros once it is used up.
struct Choice<'a, 'b>(&'a mut Unstructured<'b>);

/// Every property [MS-ODRAW] the importer reads as a number, and at the end
/// some that do not mean what they say.
#[rustfmt::skip]
const PROPS: [u16; 66] = [
    0x0004, 0x0081, 0x0082, 0x0083, 0x0084, 0x0087, 0x0088, 0x00BF, 0x00C5, 0x00FF, 0x0100, 0x0101,
    0x0102, 0x0103, 0x0104, 0x0140, 0x0141, 0x0142, 0x0143, 0x0144, 0x0147, 0x0148, 0x0149, 0x014A,
    0x0180, 0x0181, 0x0182, 0x0183, 0x0184, 0x0186, 0x018B, 0x018C, 0x018D, 0x018E, 0x01BF, 0x01C0,
    0x01C1, 0x01CB, 0x01CE, 0x01D0, 0x01D1, 0x01D2, 0x01D3, 0x01D4, 0x01D5, 0x01D6, 0x01D7, 0x01FF,
    0x0380, 0x0381, 0x0383, 0x0384, 0x0385, 0x0386, 0x0387, 0x038F, 0x0390, 0x0391, 0x0392, 0x03BF,
    0x039B, 0x053F, 0x8383, 0xC380, 0x8145, 0x0FFF,
];

/// Property modifiers of paragraphs, runs and rows that the importer reads,
/// of every size of operand; the last rows are who inserted, deleted and
/// formatted what (issue #1081), frames, effects of letters and tables.
#[rustfmt::skip]
pub(crate) const SPRMS: [u16; 115] = [
    0x2403, 0x2461, 0x2405, 0x2406, 0x2407, 0x2431, 0x240C, 0x242A, 0x2416, 0x2417, 0x2441, 0x246D,
    0x245B, 0x245C, 0x2640, 0x260A, 0x460B, 0x4600, 0x840E, 0x840F, 0x8411, 0x845D, 0x845E, 0x8460,
    0x6412, 0xA413, 0xA414, 0x6424, 0x6425, 0x6426, 0x6427, 0x6428, 0xC64E, 0xC64F, 0xC650, 0xC651,
    0xC652, 0xC64D, 0x442D, 0xC60D, 0xC615, 0x0835, 0x083C, 0x2A3E, 0x4A43, 0x4A4F, 0x4A30, 0x6870,
    0x6A03, 0x6A09, 0x0855, 0x0806, 0xCA71, 0x4866, 0x8840, 0x4852, 0x4845, 0xD608, 0x0800, 0x0801,
    0x4804, 0x4863, 0x6805, 0x6864, 0x2A83, 0xCA89, 0xCA57, 0x2664, 0xC66F, 0x3668, 0xD667, 0x2423,
    0x2430, 0x261B, 0x442B, 0x442C, 0x8418, 0x8419, 0x841A, 0x842E, 0x842F, 0x0838, 0x0839, 0x0854,
    0x0858, 0x2A53, 0x3615, 0x5400, 0x548A, 0x5624, 0x7629, 0x9601, 0x9602, 0xD605, 0xD609, 0xD612,
    0xD613, 0xD620, 0xD632, 0xD633, 0xD634, 0xD635, 0xD639, 0xD670, 0xF614, 0xF636, 0x360D, 0x940E,
    0x940F, 0x9410, 0x9411, 0x941E, 0x941F, 0x3465, 0xD642,
];

/// The modifiers among them whose operand names an author, seven bytes long.
const PROPERTY_MARKS: [u16; 4] = [0xCA89, 0xCA57, 0xC66F, 0xD667];

impl Choice<'_, '_> {
    fn below(&mut self, n: u32) -> u32 {
        self.0.int_in_range(0..=n - 1).unwrap_or(0)
    }

    fn byte(&mut self) -> u8 {
        self.0.arbitrary().unwrap_or(0)
    }

    /// A number: small, at a limit, or any.
    fn number(&mut self) -> i32 {
        let near = i32::from(self.byte() as i8);
        match self.byte() % 8 {
            0..=2 => near,
            3 => near * 65_536,
            4 => i32::MIN,
            5 => i32::MAX,
            _ => self.0.arbitrary().unwrap_or(0),
        }
    }

    fn sprm(&mut self) -> Vec<u8> {
        let op = match self.byte() % 8 {
            0 => self.0.arbitrary().unwrap_or(0),
            _ => SPRMS[self.below(SPRMS.len() as u32) as usize],
        };
        let mut b = op.to_le_bytes().to_vec();
        let size = match op >> 13 {
            0 | 1 => 1,
            3 => 4,
            6 => {
                let cb = match PROPERTY_MARKS.contains(&op) {
                    true => 7,
                    false => self.byte() % 24,
                };
                b.push(cb);
                usize::from(cb)
            }
            7 => 3,
            _ => 2,
        };
        b.extend((0..size).map(|_| self.byte()));
        b
    }

    fn formatting(&mut self) -> Vec<u8> {
        (0..self.below(4)).flat_map(|_| self.sprm()).collect()
    }

    /// One to three paragraphs behind `mark`.
    fn story(&mut self, mark: Option<Run>) -> Vec<Para> {
        let (mut mark, last) = (mark, self.below(3));
        let paragraph = |i| {
            let text = match self.byte() % 6 {
                0 => "",
                1 => "note text",
                2 => "\u{13} PAGE \u{14}1\u{15} of \u{13} HYPERLINK \"http://a.b\" \u{14}x\u{15}",
                3 => "\u{13} TOC \u{14}open to the end",
                4 => "نص \u{1}\u{2}\u{5}\u{8}\u{28}",
                _ => "a\tb\u{B}c\u{C}",
            };
            let mut runs: Vec<_> = mark.take().into_iter().collect();
            if !text.is_empty() {
                runs.push(run(text, self.formatting()));
            }
            let papx = self.formatting();
            match (i, self.byte() % 8) {
                (1, 0) => Para::cell("cell", papx),
                _ => Para::new(runs, papx),
            }
        };
        (0..=last).map(paragraph).collect()
    }

    fn shape(&mut self, id: u32, cp: u32) -> ShapeSpec {
        let props = (0..self.below(9)).map(|_| {
            let id = PROPS[self.below(PROPS.len() as u32) as usize];
            (id, self.number())
        });
        ShapeSpec {
            id,
            props: props.collect(),
            flags: u32::from(self.byte()) << 4,
            texts: match self.byte() % 4 {
                0 => vec![(0x0380, "Name \"1\"".into()), (0x0381, "<&\u{1}".into())],
                _ => Vec::new(),
            },
            cp,
            rect: [(); 4].map(|_| self.number()),
            place: self.0.arbitrary().unwrap_or(0),
            ..ShapeSpec::default()
        }
    }

    /// What `shape` is when it is no picture: its kind, the outline it brings
    /// along, the shapes in it (issue #581).
    fn drawn(&mut self, shape: &mut ShapeSpec, depth: u8) {
        shape.form = match self.byte() % 4 {
            0 => None,
            _ => Some(u16::from(self.byte())),
        };
        if self.byte() % 4 == 1 {
            shape.data = [(0x0145, 0xFFF0), (0x0145, 8), (0x0146, 2), (0x0156, 8)]
                .map(|(id, size)| {
                    let elements: Vec<u8> = (0..self.below(64)).map(|_| self.byte()).collect();
                    (id, array(size, &elements))
                })
                .into();
        }
        if depth < 3 && self.byte() % 4 == 1 {
            shape.space = [(); 4].map(|_| self.number());
            for i in 0..self.below(4) {
                let mut member = self.shape(8 * shape.id + i, 0);
                self.drawn(&mut member, depth + 1);
                shape.members.push(member);
            }
        }
    }

    /// A paragraph with a form field (issue #1083), whose data goes behind
    /// what is in `stream`.
    fn form_field(&mut self, stream: &mut Vec<u8>) -> Para {
        const CODES: [&str; 4] = ["FORMTEXT", "FORMCHECKBOX", "FORMDROPDOWN", "PAGE"];
        const TEXTS: [&str; 4] = ["", "Name \"1\"", "<&\u{1}\u{FFFF}", "مرحبا"];
        let which = self.below(4) as usize;
        let mut text = || TEXTS[self.below(4) as usize];
        let (name, texts) = (text(), [text(), text(), text()]);
        let entries = [text(), text(), text()];
        let kind = match self.byte() % 4 {
            0 => self.byte().into(),
            _ => which as u16,
        };
        let first = match which {
            0 => First::Text(TEXTS[self.below(4) as usize]),
            _ => First::State(self.byte().into()),
        };
        let sizes = [self.byte(), self.byte()].map(u16::from);
        let bits = u16::from(self.byte()) << 8 | u16::from(self.byte()) << 2 | kind;
        let mut own = data(bits, sizes, name, first, texts, &entries);
        if self.byte() % 4 == 1 {
            let at = self.below(own.len() as u32) as usize;
            own[at] = self.byte();
        }
        let at = stream.len();
        stream.extend(own);
        let result = TEXTS[self.below(4) as usize];
        Para::new(field(CODES[which], at, result), self.formatting())
    }

    fn picture(&mut self) -> Vec<u8> {
        let kind = [
            0xF01E, 0xF01D, 0xF01A, 0xF01B, 0xF01C, 0xF01F, 0xF029, 0xF007,
        ];
        let bytes = [&b"\x89PNG\r\n\x1a\n"[..], &[0; 60], &[0xFF; 60], &[40; 80]];
        picture(kind[self.below(8) as usize], bytes[self.below(4) as usize])
    }

    fn levels(&mut self) -> Vec<LevelSpec> {
        let texts = ["{1}.", "{1}.{2}", "\u{F0B7}", "", "{9}{9}{9}", "(%1)"];
        let count = if self.byte().is_multiple_of(2) { 9 } else { 1 };
        let level = |_| LevelSpec {
            start: self.number(),
            indent: (self.number() as i16, self.number() as i16),
            chpx: self.formatting(),
            legal: self.byte().is_multiple_of(4),
            ..LevelSpec::new(self.byte() % 64, texts[self.below(6) as usize])
        };
        (0..count).map(level).collect()
    }
}

/// The text of `spec` in pieces of any length, stored in any order, each with
/// properties of its own (2.9.214 `Prm`), formatted on pages that hold few
/// runs; now and then a piece the file has no text for, or a run no page tells
/// of (issue #583).
pub(super) fn scatter(u: &mut Unstructured<'_>, spec: &mut DocSpec) {
    let mut left = spec.ccp_total();
    let mut u = Choice(u);
    spec.prcs = (0..u.below(5)).map(|_| u.formatting()).collect();
    while left > 0 {
        let cps = match spec.pieces.len() {
            7 => left,
            _ => 1 + u.below(left),
        };
        left -= cps;
        let prm = match u.byte() % 4 {
            0 => 0,
            1 => u.number() as u16,
            _ => prm1(u.below(5) as u16),
        };
        spec.pieces.push(PieceSpec {
            cps,
            encoding: Encoding::Utf16,
            prm,
        });
    }
    let count = spec.pieces.len();
    let first = u.below(count.max(1) as u32) as usize;
    spec.physical_order = (0..count).map(|i| (i + first) % count).collect();
    if u.byte() % 2 == 1 {
        spec.physical_order.reverse();
    }
    if u.byte() % 8 == 1 {
        spec.lost_pieces = vec![first];
    }
    spec.runs_per_page = u.below(4) as usize;
    spec.gaps = u.byte() % 4 == 1;
    spec.fast_saved = true;
}

/// `paragraphs` behind one that refers to what `which` asks for: bit 0 notes,
/// 1 a comment, 2 shapes with pictures and text, 3 a picture in the line, 4
/// headers, 5 lists, 6 bookmarks and the document's properties; bit 7:
/// formatting of every kind on every paragraph.
pub(super) fn beside(u: &mut Unstructured<'_>, which: u8, paragraphs: Vec<Para>) -> DocSpec {
    let has = |bit: u8| which >> bit & 1 == 1;
    let mut u = Choice(u);
    let special = |c: &str| run(c, sprm::special(true));
    let mut paragraphs = paragraphs;
    if has(7) {
        for p in &mut paragraphs {
            p.papx.extend(u.formatting());
            p.mark_chpx.extend(u.formatting());
        }
    }
    if has(5) {
        for p in &mut paragraphs {
            let (list, level) = (u.byte() % 5, u.byte() % 10);
            p.papx.extend(sprm::list(i16::from(list) - 1));
            p.papx.extend(sprm::list_level(level));
        }
    }
    if which & 0b1111 != 0 {
        /* Every anchor by its place in this paragraph: 0 and 1 the notes, 2
        the comment, 3 and 4 the shapes, 5 the picture. */
        let mut runs: Vec<_> = ["\u{2}", "\u{2}", "\u{5}", "\u{8}", "\u{8}"]
            .map(special)
            .into();
        runs.push(run("\u{1}", sprm::picture(0)));
        paragraphs.insert(0, Para::new(runs, Vec::new()));
    }
    let mut spec = DocSpec::new(paragraphs);
    if has(7) {
        spec.reviewers = ["Unknown", "Someone", "\u{1}<&>"].map(String::from).into();
    }
    if has(0) {
        for (cp, notes) in [&mut spec.footnotes, &mut spec.endnotes]
            .into_iter()
            .enumerate()
        {
            notes.push(NoteSpec {
                cp: cp as u32,
                numbered: u.byte() % 4 != 0,
                paragraphs: u.story(Some(special("\u{2}"))),
            });
        }
    }
    if has(1) {
        spec.comment_authors = vec!["Someone".into(), "\u{1}<&>".into()];
        spec.n_fib = if u.byte() % 2 == 0 { 0x0101 } else { 0x00C1 };
        spec.comments.push(CommentSpec {
            cp: 2,
            author: u16::from(u.byte() % 4),
            about: (u.byte() % 4 != 0).then(|| 0..u.below(8)),
            paragraphs: u.story(Some(special("\u{5}"))),
            dttm: u.number() as u32,
            parent: u.number(),
        });
    }
    if has(2) {
        spec.drawings.store = vec![u.picture(), u.picture()];
        spec.drawings.shapes = vec![u.shape(1025, 3), u.shape(1026, 4)];
        spec.text_boxes = vec![u.story(None), u.story(None)];
        spec.box_shapes = vec![1026, 1025 + u.below(3)];
    }
    if has(3) {
        let (shape, file) = (u.shape(9, 0), u.picture());
        let goal = (u.number() as i16, u.number() as i16);
        spec.data = inline_picture(goal, (u.number() as u16, 1000), &shape, &file);
    }
    if has(4) {
        spec.headers = vec![Vec::new(); 6];
        spec.headers.push(u.story(Some(special("\u{8}"))));
        spec.headers.extend((0..5).map(|_| match u.byte() % 2 {
            0 => Vec::new(),
            _ => u.story(None),
        }));
        spec.header_text_boxes = vec![u.story(None)];
        spec.header_box_shapes = vec![2049];
        spec.drawings.header_shapes = vec![u.shape(2049, 0)];
    }
    if has(5) {
        spec.lists = ListsSpec {
            lists: vec![u.levels(), u.levels()],
            overrides: vec![(0, Vec::new()), (1, Vec::new()), (0, Vec::new())],
        };
    }
    if has(6) {
        let end = spec.ccp_total();
        spec.bookmarks = vec![BookmarkSpec {
            name: ["_Toc1", "name", "a b", ""][u.below(4) as usize].into(),
            cps: {
                let (a, b) = (u.below(end + 2), u.below(end + 2));
                a.min(b)..a.max(b)
            },
            columns: (u.byte() % 4 == 0).then(|| (u.byte(), u.byte())),
        }];
        spec.dop = (0..u.below(620)).map(|_| u.byte()).collect();
        /* The password of a protection costs 100 000 rounds of a hash. */
        if let Some(key) = spec.dop.get_mut(78..82)
            && key[0] % 32 != 0
        {
            key.fill(0);
        }
    }
    /* Last, so that what an input meant before it still means. */
    let DrawingsSpec {
        shapes,
        header_shapes,
        ..
    } = &mut spec.drawings;
    for shape in shapes.iter_mut().chain(header_shapes) {
        u.drawn(shape, 0);
    }
    if u.byte() % 2 == 1 {
        let form = u.form_field(&mut spec.data);
        spec.paragraphs.push(form);
    }
    spec
}

#[cfg(test)]
mod tests {
    use super::*;
    use format_doc::test_builder::streams;

    const N: usize = 200;

    fn inputs() -> impl Iterator<Item = Vec<u8>> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut byte = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        };
        (0..N).map(move |_| (0..900).map(|_| byte()).collect())
    }

    /// Undamaged, what the generator puts beside the text is read: every kind
    /// of it reaches the document in a good part of the images.
    #[test]
    fn what_stands_beside_the_text_reaches_the_document() {
        let kinds = [
            "notes",
            "comments",
            "text boxes",
            "pictures",
            "headers",
            "lists",
        ];
        let mut found = [0usize; 6];
        for data in inputs() {
            let text = vec![Para::plain("one"), Para::plain("two")];
            let spec = beside(&mut Unstructured::new(&data), 0xFF, text);
            let Ok(import) = format_doc::read_doc(&format_doc::test_builder::build(&spec)) else {
                continue;
            };
            let doc = import.document;
            let boxes = |b: &engine::Block| match b {
                engine::Block::Paragraph(p) => p
                    .inline_objects
                    .iter()
                    .any(|o| matches!(o.kind, engine::InlineKind::TextBox { .. })),
                _ => false,
            };
            let here = [
                !doc.footnote_stories.is_empty() && !doc.endnote_stories.is_empty(),
                !doc.comment_defs.is_empty(),
                doc.blocks.iter().any(boxes),
                !doc.media.is_empty(),
                !doc.headers.is_empty(),
                !doc.numbering.num_instances.is_empty(),
            ];
            for (n, here) in found.iter_mut().zip(here) {
                *n += usize::from(here);
            }
        }
        for (kind, n) in kinds.iter().zip(found) {
            assert!(n * 5 >= N, "only {n} of {N} images show {kind}: {found:?}");
        }
    }

    /// Scattered over pieces and pages, a text is still read, and what its
    /// pieces say about it reaches the document.
    #[test]
    fn a_scattered_text_reaches_the_document() {
        let (mut read, mut paged, mut formatted) = (0, 0, 0);
        let shown = |spec: &DocSpec| {
            let import = format_doc::read_doc(&format_doc::test_builder::build(spec));
            import.ok().map(|i| format!("{:?}", i.document.blocks))
        };
        for data in inputs() {
            let mut u = Unstructured::new(&data);
            let text = vec![Para::plain("one two three"), Para::plain("four five")];
            let mut spec = beside(&mut u, 0x80, text);
            scatter(&mut u, &mut spec);
            /* A page is 512 bytes: three for what is in front of the
            formatting, one each for that of letters and paragraphs. */
            paged += usize::from(streams(&spec).0.len() > 5 * 512);
            let with = shown(&spec);
            read += usize::from(with.is_some());
            for piece in &mut spec.pieces {
                piece.prm = 0;
            }
            formatted += usize::from(with.is_some() && with != shown(&spec));
        }
        let reached = [read, paged, formatted];
        assert!(
            reached.iter().all(|n| n * 5 >= N),
            "of {N} only {reached:?}"
        );
    }
}
