//! Issue #806 — the pictures of an RTF, and the places the HTML beside it has
//! for them. The texts are written here, in the shapes Word writes them.

use super::*;
use crate::html::{HtmlTarget, PictureSkip, from_html_blocks_into};
use crate::{Block, DocumentTree, InlineKind};
use std::fmt::Write as _;

const MOST: usize = 1 << 20;

fn png(tag: u8) -> Vec<u8> {
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    data.extend([tag; 40]);
    data
}

fn hex(data: &[u8]) -> String {
    let mut out = String::new();
    for (i, byte) in data.iter().enumerate() {
        /* Word breaks the lines. */
        if i % 39 == 38 {
            out.push_str("\r\n");
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// A picture in the line, `w` by `h` twips on the page, as Word writes it.
fn in_line(kind: &str, (w, h): (i64, i64), data: &[u8]) -> String {
    format!(
        "{{\\*\\shppict{{\\pict{{\\*\\picprop\\shplid1025{{\\sp{{\\sn shapeType}}{{\\sv 75}}}}\
         {{\\sp{{\\sn pib}}{{\\sv {{\\pict\\pngblip ffff}}}}}}}}\
         \\picscalex50\\picscaley50\\piccropl0\\piccropr0\\piccropt0\\piccropb0\
         \\picw1000\\pich1000\\picwgoal{}\\pichgoal{}\\{kind}\\bliptag-1701{{\\*\\blipuid \
         0123456789abcdef0123456789abcdef}}{}}}}}{{\\nonshppict{{\\pict\\picscalex50\\wmetafile8 \
         010009000003}}}}",
        w * 2,
        h * 2,
        hex(data)
    )
}

/// The same beside the text.
fn floating((w, h): (i64, i64), data: &[u8]) -> String {
    format!(
        "{{\\shp{{\\*\\shpinst\\shpleft100\\shptop200\\shpright{}\\shpbottom{}\\shpfhdr0\
         {{\\sp{{\\sn shapeType}}{{\\sv 75}}}}{{\\sp{{\\sn pib}}{{\\sv {{\\pict\\picscalex100\
         \\picwgoal9999\\pichgoal9999\\jpegblip {}}}}}}}{{\\sp{{\\sn fillBlip}}{{\\sv \
         {{\\pict\\pngblip eeee}}}}}}}}{{\\shprslt{{\\pict\\wmetafile8 dddd}}}}}}",
        100 + w,
        200 + h,
        hex(data)
    )
}

fn rtf(body: &str) -> String {
    format!(
        "{{\\rtf1\\adeflang1025\\ansi{{\\fonttbl{{\\f0\\froman{{\\*\\panose 02020603}}Times;}}}}\
         {{\\*\\listpicture{{\\pict\\pngblip aaaa}}}}{{\\stylesheet{{\\ql Normal;}}}}\
         {{\\header \\pard {{\\pict\\pngblip bbbb}}\\par}}\\pard\\plain {body}\\par}}"
    )
}

fn img(name: &str, (w, h): (i64, i64)) -> String {
    format!(
        "<img width={} height={} src=\"file:///C:/Users/x/AppData/Temp/{name}\" v:shapes=\"P_1\">",
        w / 15,
        h / 15
    )
}

fn read(rtf: &str, html: &str) -> Vec<(String, Vec<u8>)> {
    let short = |name: &str| name.rsplit('/').next().unwrap_or_default().to_owned();
    let read = |size: usize| -> Vec<_> {
        let mut pictures = RtfPictures::new(MOST, MOST * 4);
        for piece in rtf.as_bytes().chunks(size) {
            pictures.feed(piece);
        }
        let all = pictures.for_html(html).into_iter();
        all.map(|p| (short(&p.name), p.blob.data.to_vec()))
            .collect()
    };
    let whole = read(usize::MAX);
    /* However it is cut into pieces. */
    assert_eq!(read(1), whole);
    assert_eq!(read(7), whole);
    whole
}

const A: (i64, i64) = (3000, 1500);
const B: (i64, i64) = (1500, 1500);

#[test]
fn every_picture_goes_to_its_place() {
    let jpeg = [&[0xff, 0xd8, 0xff, 0xe0][..], &[7; 30]].concat();
    let text = rtf(&format!(
        "one {} two {{\\b bold}} {} \\'e1\\u1575?",
        in_line("pngblip", A, &png(1)),
        floating(B, &jpeg)
    ));
    let html = format!(
        "<p>one <!--[if gte vml 1]><v:shape><v:imagedata src=\"file:///C:/x.png\"/></v:shape>\
         <![endif]--><![if !vml]>{}<![endif]> two {}</p>",
        img("a.png", A),
        img("b.jpg", B)
    );
    let want = [("a.png".to_owned(), png(1)), ("b.jpg".to_owned(), jpeg)];
    assert_eq!(read(&text, &html), want);
}

/// The picture is the last thing said of a shape: the size of that shape is not
/// the size of the next picture in the text.
#[test]
fn a_picture_behind_a_shape_has_a_size_of_its_own() {
    let shape =
        floating(B, &png(1)).replace("{\\sp{\\sn fillBlip}{\\sv {\\pict\\pngblip eeee}}}", "");
    assert!(!shape.contains("fillBlip"));
    let text = rtf(&(shape + &in_line("pngblip", A, &png(2))));
    let html = img("shape", B) + &img("text", A);
    let want = [("shape".to_owned(), png(1)), ("text".to_owned(), png(2))];
    assert_eq!(read(&text, &html), want);
}

/// The whole way: both pictures are in the document, under keys of its own.
#[test]
fn the_html_shows_them() {
    let text = rtf(&[
        in_line("pngblip", A, &png(1)),
        in_line("pngblip", B, &png(2)),
    ]
    .concat());
    let html = format!("<p>one {}</p><p>{} two</p>", img("a", A), img("b", B));
    let doc = DocumentTree::from_text("x");
    let mut pictures = RtfPictures::new(MOST, MOST);
    pictures.feed(text.as_bytes());
    let brought = pictures.for_html(&html);
    let paste = |brought: &[BroughtPicture], room: u64| {
        let mut target = HtmlTarget::new(&doc).with_pictures(brought, MOST, room);
        let blocks = from_html_blocks_into(&html, &mut target);
        let adopted = target.finish();
        let objects = blocks.iter().filter_map(Block::as_paragraph);
        let sizes: Vec<_> = objects
            .flat_map(|p| &p.inline_objects)
            .map(|o| match &o.kind {
                InlineKind::Image {
                    width_emu,
                    height_emu,
                    ..
                } => (width_emu / 635, height_emu / 635),
                other => panic!("{other:?}"),
            })
            .collect();
        (sizes, adopted.media.len(), adopted.skipped)
    };
    assert_eq!(paste(&brought, 1000), (vec![A, B], 2, vec![]));
    /* Without them it is said, as before. */
    let missing = |why, n| vec![(why, n)];
    let none = paste(&[], 1000);
    assert_eq!(none, (vec![], 0, missing(PictureSkip::LinkedFile, 2)));
    /* There is room for one of them. */
    let one = paste(&brought, 60);
    assert_eq!(one, (vec![A], 1, missing(PictureSkip::NoRoom, 1)));
}

#[test]
fn when_one_is_missing_the_sizes_say_which() {
    let text = rtf(&[
        in_line("pngblip", A, &png(1)),
        in_line("pngblip", B, &png(2)),
    ]
    .concat());
    let (a, b) = (("a".to_owned(), png(1)), ("b".to_owned(), png(2)));
    let small = (300, 300);
    let html = |all: &[(&str, (i64, i64))]| -> String {
        all.iter().map(|(name, size)| img(name, *size)).collect()
    };
    let drawn = html(&[("a", A), ("drawing", small), ("b", B)]);
    assert_eq!(read(&text, &drawn), [a.clone(), b.clone()]);
    /* Two places it could be: nobody guesses. */
    let twice = html(&[("a", A), ("a2", A), ("b", B)]);
    assert_eq!(read(&text, &twice), std::slice::from_ref(&b));
    /* A group of shapes is one drawing, which is in neither. */
    let group = format!("{{\\shpgrp{{\\*\\shpinst {}}}}}", floating(B, &png(9)));
    let text = rtf(&[
        in_line("pngblip", A, &png(1)),
        group,
        in_line("pngblip", B, &png(2)),
    ]
    .concat());
    assert_eq!(read(&text, &drawn), [a, b]);
}

#[test]
fn a_note_has_its_picture_behind_the_text() {
    let note = format!(
        "{{\\super\\chftn {{\\footnote \\pard {}}}}}",
        in_line("pngblip", A, &png(1))
    );
    let text = rtf(&format!("x{note} y {}", in_line("pngblip", A, &png(2))));
    let html = img("text", A) + &img("note", A);
    let want = [("text".to_owned(), png(2)), ("note".to_owned(), png(1))];
    assert_eq!(read(&text, &html), want);
}

#[test]
fn raw_bytes_and_drawings_and_what_is_cut_off() {
    /* Behind `\bin` a brace is a byte like any other. */
    let mut data = png(1);
    data.extend(b"}{\\}");
    let mut bytes = format!(
        "{{\\rtf1 {{\\pict\\picwgoal3000\\pichgoal1500\\piccropl300\\pngblip\\bin{} ",
        data.len()
    );
    bytes.extend(data.iter().map(|b| char::from(*b)));
    let raw: Vec<u8> = bytes.chars().map(|c| c as u8).chain(*b"} end}").collect();
    let mut pictures = RtfPictures::new(MOST, MOST);
    pictures.feed(&raw);
    let got = pictures.for_html(&img("a", (2700, 1500)));
    assert_eq!(got[0].blob.data.to_vec(), data);
    assert_eq!(got[0].framing.unwrap().crop.left, 10_000);

    /* A drawing gets the head of a file, which says how large it is. */
    let drawing = [1, 0, 9, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let text = rtf(&in_line("wmetafile8", A, &drawing));
    let (_, file) = read(&text, &img("a", A)).remove(0);
    assert_eq!(&file[..4], [0xd7, 0xcd, 0xc6, 0x9a]);
    assert_eq!(file[22..], drawing);
    let words: Vec<u16> = file[..22]
        .chunks(2)
        .map(|w| u16::from_le_bytes([w[0], w[1]]))
        .collect();
    assert_eq!(words[5..7], [6000, 3000]);
    assert_eq!(words.iter().fold(0, |sum, word| sum ^ word), 0);
}

#[test]
fn whatever_it_is_reading_it_ends() {
    let html = img("a", A);
    let nothing: [String; 11] = [
        String::new(),
        "}}}}".into(),
        "{".repeat(100_000),
        "{\\pict".repeat(50_000),
        "{\\*".repeat(50_000) + &"}".repeat(100_000),
        "\\".repeat(1001),
        format!("{{\\pict\\pngblip\\bin{} ab}}", u64::MAX),
        "{\\pict\\pngblip\\bin-5 abcd}".into(),
        format!("{{\\pict\\{} 89504e47}}", "a".repeat(100_000)),
        "{\\pict\\pngblip 8950 zz 4e}".into(),
        "{\\pict\\picwgoal99999999999999999999\\picscalex-7\\pngblip 00}".into(),
    ];
    for text in &nothing {
        assert_eq!(read(text, &html), [], "{:.60}", text);
    }
    /* A copy that is cut off has what was whole in it. */
    let cut = "{\\sp{\\sn pib}{\\sv {\\pict\\pngblip 89504e470d0a1a0a}{\\pict\\pngblip 8950";
    assert_eq!(read(cut, &html).len(), 1);
    /* Too large, too many: the others are there. */
    let large = png(1).repeat(MOST / 40);
    let text = rtf(&[
        in_line("pngblip", B, &large),
        in_line("pngblip", A, &png(2)),
    ]
    .concat());
    let both = img("large", B) + &html;
    assert_eq!(read(&text, &both), [("a".to_owned(), png(2))]);
    let many = rtf(&in_line("pngblip", A, &png(3)).repeat(MAX_PICTURES + 50));
    let places: String = (0..MAX_PICTURES + 50)
        .map(|i| img(&i.to_string(), A))
        .collect();
    assert_eq!(read(&many, &places).len(), MAX_PICTURES);
}
