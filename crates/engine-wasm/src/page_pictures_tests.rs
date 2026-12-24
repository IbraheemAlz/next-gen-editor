//! Issue #1179 — which pictures get a bitmap, how large, and which goes first.

use super::*;
use engine::{ImageBlob, ImageCrop};
use kurbo::Rect;
use std::cell::Cell;
use std::rc::Rc;

/// A bitmap that says whether it was closed.
#[derive(Clone)]
struct Fake {
    size: (u32, u32),
    closed: Rc<Cell<bool>>,
}

impl Bitmap for Fake {
    fn size(&self) -> (u32, u32) {
        self.size
    }
    fn close(&self) {
        self.closed.set(true);
    }
    fn washed_out(&self) -> Option<Self> {
        Some(fake(self.size))
    }
}

fn fake(size: (u32, u32)) -> Fake {
    Fake {
        size,
        closed: Rc::default(),
    }
}

/// The head of a PNG of `width x height` pixels; `body` makes it another file.
fn png(width: u32, height: u32, body: &[u8]) -> Vec<u8> {
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    v.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R']);
    v.extend_from_slice(&width.to_be_bytes());
    v.extend_from_slice(&height.to_be_bytes());
    v.extend_from_slice(body);
    v
}

fn blob(bytes: Vec<u8>) -> ImageBlob {
    ImageBlob {
        content_type: "image/png".to_string(),
        data: bytes.into(),
    }
}

/// A photo of 12 megapixels.
fn photo(body: &[u8]) -> ImageBlob {
    blob(png(4032, 3024, body))
}

fn shown(name: &str, width: f64, height: f64) -> Shown {
    Shown {
        name: name.to_string(),
        width,
        height,
    }
}

fn on(page: usize, shown: Vec<Shown>) -> OnPage {
    OnPage { page, shown }
}

/// What the worker does with an entry: ask for the file, decode, hand it over.
fn decode(held: &mut Bitmaps<Fake>, media: &Media, want: &Wanted) -> Fake {
    let file = foreign_pictures::file_of(media, &want.name).expect("the file");
    let natural = engine::pixel_size(&file.data).expect("its size");
    let (width, height) = (f64::from(want.width), f64::from(want.height));
    let size = decoded_size(natural, width, height);
    let made = fake(size.unwrap_or(natural));
    let sign = fingerprint(&file.data);
    assert_eq!(want.sign, format!("{sign:016x}"));
    held.put(
        want.name.clone(),
        made.clone(),
        sign,
        size.map(|_| (width, height)),
    );
    made
}

/// … until no page wants anything any more.
fn decode_all(held: &mut Bitmaps<Fake>, media: &Media, pages: &[OnPage]) -> usize {
    for round in 0..500 {
        let wanted = held.wanted(pages, media);
        let Some(first) = wanted.first() else {
            return round;
        };
        decode(held, media, first);
    }
    panic!("the same pictures are asked for again and again");
}

fn names(wanted: &[Wanted]) -> Vec<&str> {
    wanted.iter().map(|w| w.name.as_str()).collect()
}

fn pixels(held: &Bitmaps<Fake>) -> f64 {
    held.0.values().map(Held::pixels).sum()
}

#[test]
fn of_a_hundred_photos_only_those_on_the_pages_are_decoded_the_nearest_first() {
    let media: Media = (0..100).map(|i| (format!("p{i}"), photo(&[i]))).collect();
    let mut held = Bitmaps::<Fake>::default();
    let pages = [
        on(4, vec![shown("p40", 600.0, 450.0)]),
        on(
            5,
            vec![shown("p50", 600.0, 450.0), shown("p51", 600.0, 450.0)],
        ),
    ];
    assert_eq!(names(&held.wanted(&pages, &media)), ["p40", "p50", "p51"]);
    assert_eq!(decode_all(&mut held, &media, &pages), 3);
    /* As large as they are drawn: 3 x 1 MB, not 3 x 48. */
    assert_eq!(pixels(&held), 3.0 * 600.0 * 450.0);
}

#[test]
fn a_photo_is_decoded_at_the_size_it_is_drawn_and_a_small_picture_as_it_is() {
    let photo = (4032, 3024);
    assert_eq!(decoded_size(photo, 623.2, 467.4), Some((624, 468)));
    /* Half its pixels or more are drawn: all of them. */
    assert_eq!(decoded_size(photo, 3000.0, 2250.0), None);
    assert_eq!(decoded_size(photo, 9000.0, 6750.0), None);
    assert_eq!(decoded_size((160, 100), 20.0, 12.0), None);
    /* Stretched: no side has more pixels than the file. */
    assert_eq!(decoded_size((1000, 1000), 3000.0, 100.0), Some((1000, 100)));
    assert_eq!(decoded_size((5000, 5000), 0.0, 0.0), Some((1, 1)));
}

fn draw(name: &str, rect: Rect, crop: ImageCrop) -> DisplayCmd {
    DisplayCmd::DrawImage {
        rect,
        media_key: name.to_string(),
        crop,
        washout: false,
    }
}

#[test]
fn a_crop_asks_for_the_whole_picture_as_large_as_its_part_is_drawn() {
    /* The middle half of the width and the upper quarter of the height. */
    let crop = ImageCrop {
        left: 25_000,
        right: 25_000,
        top: 0,
        bottom: 75_000,
    };
    let list = [draw("p", Rect::new(10.0, 10.0, 310.0, 110.0), crop)];
    assert_eq!(shown_in(&list), [shown("p", 600.0, 400.0)]);
    /* Room around the picture: it is drawn smaller than its frame. */
    let padded = ImageCrop {
        left: -100_000,
        ..ImageCrop::default()
    };
    let list = [draw("p", Rect::new(0.0, 0.0, 300.0, 100.0), padded)];
    assert_eq!(shown_in(&list), [shown("p", 150.0, 100.0)]);
}

#[test]
fn a_turned_picture_is_as_large_as_an_upright_one_and_the_largest_use_counts() {
    let whole = ImageCrop::default();
    let list = [
        DisplayCmd::PushTransform(Affine::rotate(std::f64::consts::FRAC_PI_2)),
        draw("p", Rect::new(0.0, 0.0, 300.0, 200.0), whole),
        DisplayCmd::PushTransform(Affine::scale_non_uniform(2.0, 3.0)),
        draw("q", Rect::new(0.0, 0.0, 300.0, 200.0), whole),
        DisplayCmd::PopTransform,
        DisplayCmd::PopTransform,
        draw("p", Rect::new(0.0, 0.0, 150.0, 250.0), whole),
    ];
    let got = shown_in(&list);
    assert_eq!(got[0], shown("p", 300.0, 250.0));
    assert_eq!(got[1], shown("q", 600.0, 600.0));
}

#[test]
fn a_zoom_asks_again_and_the_old_bitmap_stays_until_then() {
    let media = Media::from([("p".to_string(), photo(b"p"))]);
    let mut held = Bitmaps::<Fake>::default();
    let at = |zoom: f64| [on(0, vec![shown("p", 600.0 * zoom, 450.0 * zoom)])];
    let first = decode(&mut held, &media, &held_first(&media, &at(1.0)));
    assert!(held.wanted(&at(1.0), &media).is_empty());
    assert!(held.wanted(&at(1.01), &media).is_empty(), "a rounded page");
    assert!(held.wanted(&at(0.5), &media).is_empty(), "smaller is there");

    let wanted = held.wanted(&at(2.0), &media);
    assert_eq!(names(&wanted), ["p"]);
    assert!(held.get("p", false).is_some() && !first.closed.get());
    let second = decode(&mut held, &media, &wanted[0]);
    assert_eq!(second.size, (1200, 900));
    assert!(first.closed.get(), "its pixels are given back");

    /* From half of its pixels on it has them all: nothing more to ask. */
    let wanted = held.wanted(&at(5.0), &media);
    assert_eq!(decode(&mut held, &media, &wanted[0]).size, (4032, 3024));
    assert!(held.wanted(&at(20.0), &media).is_empty());
}

fn held_first(media: &Media, pages: &[OnPage]) -> Wanted {
    let mut none = Bitmaps::<Fake>::default();
    none.wanted(pages, media).swap_remove(0)
}

/// Issue #506 — insert A (`nge_img_1`), undo, insert B: the same name.
#[test]
fn a_name_that_means_another_picture_by_now_is_decoded_again() {
    let pages = [on(0, vec![shown("nge_img_1", 300.0, 200.0)])];
    let mut media = Media::from([("nge_img_1".to_string(), photo(&[1; 4000]))]);
    let mut held = Bitmaps::<Fake>::default();
    decode_all(&mut held, &media, &pages);
    let mut other = [1; 4000];
    other[2000] = 9;
    other[1000..1100].fill(7);
    media.insert("nge_img_1".to_string(), photo(&other));
    assert_eq!(names(&held.wanted(&pages, &media)), ["nge_img_1"]);
    decode_all(&mut held, &media, &pages);
    /* And one that is gone is nobody's. */
    media.clear();
    assert!(held.wanted(&pages, &media).is_empty());
}

#[test]
fn without_room_the_pages_farthest_from_the_view_let_go_first() {
    /* Each 8 MB: eight that nobody sees are the bound. */
    let mut media: Media = (0..20)
        .map(|i| (format!("p{i:02}"), blob(png(2048, 1024, &[i]))))
        .collect();
    let one = |i: usize| on(i, vec![shown(&format!("p{i:02}"), 2048.0, 1024.0)]);
    let mut held = Bitmaps::<Fake>::default();
    let mut made = Vec::new();
    for i in 0..12 {
        let wanted = held.wanted(&[one(i)], &media);
        made.push(decode(&mut held, &media, &wanted[0]));
        held.wanted(&[one(i)], &media);
        assert!(pixels(&held) <= MAX_HIDDEN + 2048.0 * 1024.0);
    }
    let gone = |made: &[Fake]| -> Vec<usize> {
        (0..made.len()).filter(|i| made[*i].closed.get()).collect()
    };
    assert_eq!(gone(&made), [0, 1, 2]);
    /* Back to page 6, which is there: 11 is the farthest now. */
    assert!(held.wanted(&[one(6)], &media).is_empty());
    assert_eq!(decode_all(&mut held, &media, &[one(6), one(2)]), 1);
    held.wanted(&[one(6)], &media);
    assert_eq!(gone(&made), [0, 1, 2, 11]);
    /* One that was deleted goes before any other. */
    media.remove("p07");
    assert_eq!(decode_all(&mut held, &media, &[one(6), one(1)]), 1);
    held.wanted(&[one(6)], &media);
    assert_eq!(gone(&made), [0, 1, 2, 7, 11]);
}

/// A header names no size: the bitmap has all the pixels, and that is it.
#[test]
fn a_file_that_does_not_say_its_size_is_decoded_once() {
    let media: Media = (0..90)
        .map(|i| (format!("p{i:02}"), blob(vec![b'B', b'M', i])))
        .collect();
    let some = |names: std::ops::Range<usize>| -> Vec<Shown> {
        names
            .map(|i| shown(&format!("p{i:02}"), 60.0, 40.0))
            .collect()
    };
    let mut held = Bitmaps::<Fake>::default();
    let pages = [on(0, some(0..90))];
    for name in media.keys() {
        let sign = fingerprint(&media[name].data);
        held.put(name.clone(), fake((4000, 3000)), sign, None);
    }
    assert!(held.wanted(&pages, &media).is_empty());
    assert_eq!(held.whole_size("p00"), Some((4000, 3000)));
}

#[test]
fn a_page_full_of_cropped_photos_stays_within_the_bound() {
    let media: Media = (0..60).map(|i| (format!("p{i:02}"), photo(&[i]))).collect();
    /* A tenth of each photo fills its frame: every pixel is asked for. */
    let all: Vec<Shown> = media.keys().map(|k| shown(k, 4000.0, 3000.0)).collect();
    let pages = [on(0, all)];
    let mut held = Bitmaps::<Fake>::default();
    assert_eq!(decode_all(&mut held, &media, &pages), 60);
    assert!(pixels(&held) <= MAX_PIXELS, "{}", pixels(&held));

    /* Three that were decoded whole when they were alone make room, too. */
    let mut held = Bitmaps::<Fake>::default();
    let alone = [on(0, pages[0].shown[..3].to_vec())];
    decode_all(&mut held, &media, &alone);
    decode_all(&mut held, &media, &pages);
    assert!(pixels(&held) <= MAX_PIXELS, "{}", pixels(&held));
}

#[test]
fn a_new_document_gives_every_pixel_back() {
    let media = Media::from([("p".to_string(), photo(b"p"))]);
    let mut held = Bitmaps::<Fake>::default();
    let want = held_first(&media, &[on(0, vec![shown("p", 600.0, 450.0)])]);
    let made = decode(&mut held, &media, &want);
    let washed = held.get("p", true).expect("the pale one");
    assert!(!washed.closed.get());
    held.clear();
    assert!(made.closed.get() && washed.closed.get());
    assert!(held.get("p", false).is_none());
}

/// Whatever sizes come, the asking ends and the bound holds.
#[test]
fn the_asking_ends_for_any_sizes() {
    let mut seed = 7_u32;
    let mut next = |below: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 8) % below
    };
    for _ in 0..40 {
        let count = 1 + next(30);
        let media: Media = (0..count)
            .map(|i| {
                let size = (1 + next(9000), 1 + next(9000));
                (format!("p{i}"), blob(png(size.0, size.1, &i.to_le_bytes())))
            })
            .collect();
        let mut held = Bitmaps::<Fake>::default();
        for _ in 0..4 {
            let pages: Vec<OnPage> = (0..1 + next(4))
                .map(|page| {
                    let some = (0..next(12)).map(|_| {
                        let name = format!("p{}", next(count));
                        shown(&name, f64::from(next(20_000)), f64::from(next(20_000)))
                    });
                    on(page as usize, some.collect())
                })
                .collect();
            decode_all(&mut held, &media, &pages);
        }
    }
}
