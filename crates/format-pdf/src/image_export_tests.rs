//! Issue #121 — end-to-end image XObject tests: a laid-out page with an
//! inline PNG (with alpha), an inline JPEG and a floating image behind the
//! text, exported under every profile and parsed back structurally.

use super::image::test_images::{jpeg, png as make_png};
use super::*;
use engine::ImageBlob;
use layout::paragraph::InlineObjectInfoKind;
use layout::{
    FloatAnchorRef, FloatBox, FloatWrap, InlineObjectInfo, InlinePicture, Margins, ParagraphConfig,
    Point, Size, StyleSpan, layout_paragraph,
};
use std::io::Read;
use std::sync::Arc;
use text_pipeline::{Alignment, ShapingDirection};

const TEXT: &str = "Pic \u{FFFC} and \u{FFFC} end";
/// PNG 4×3 RGBA: pixel (x, y) = (10x, 20y, 99, alpha) with alpha 255 on the
/// first row and 64 elsewhere.
const PNG_W: u32 = 4;
const PNG_H: u32 = 3;

fn png_pixels() -> Vec<u8> {
    let mut px = Vec::new();
    for y in 0..PNG_H {
        for x in 0..PNG_W {
            px.extend_from_slice(&[
                (10 * x) as u8,
                (20 * y) as u8,
                99,
                if y == 0 { 255 } else { 64 },
            ]);
        }
    }
    px
}

fn liberation_stack() -> FontStack {
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let face = LoadedFont::parse("liberation".into(), bytes).expect("parse font");
    let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
    faces.insert("liberation".to_string(), Arc::new(face));
    FontStack::from_faces(faces, "liberation")
}

fn media() -> HashMap<String, ImageBlob> {
    let mut m = HashMap::new();
    m.insert(
        "rIdPng".to_string(),
        ImageBlob {
            content_type: "image/png".into(),
            data: make_png(PNG_W, PNG_H, png::ColorType::Rgba, &png_pixels()).into(),
        },
    );
    m.insert(
        "rIdJpg".to_string(),
        ImageBlob {
            content_type: "image/jpeg".into(),
            data: jpeg(16, 8, 3).into(),
        },
    );
    m.insert(
        "rIdFloat".to_string(),
        ImageBlob {
            content_type: "image/jpeg".into(),
            data: jpeg(24, 12, 1).into(),
        },
    );
    m
}

fn float(rel: &str, behind: bool, origin: Point, size: Size, z: u32) -> FloatBox {
    FloatBox {
        origin,
        size,
        framing: engine::ImageFraming::default(),
        rel_id: rel.to_string(),
        at: 0,
        anchor: FloatAnchorRef::Body {
            block: 0,
            cell: None,
        },
        z_order: z,
        behind_doc: behind,
        hidden: false,
        frame_origin: Point { x: 0.0, y: 0.0 },
        wrap: FloatWrap::default(),
        text_box: None,
        drawing: None,
    }
}

/// The fixture page: inline PNG (40×30) + inline JPEG (50×20) in one
/// paragraph, a floating JPEG behind the text at (100, 400) 120×80, and —
/// reusing the PNG's relationship — an in-front float at (300, 500) 60×45.
fn image_page(stack: &FontStack) -> PageBox {
    let png_at = TEXT.find('\u{FFFC}').unwrap() as u32;
    let jpg_at = TEXT.rfind('\u{FFFC}').unwrap() as u32;
    let objects = [
        InlineObjectInfo {
            at: png_at,
            width_px: 40.0,
            height_px: 30.0,
            kind: InlineObjectInfoKind::Image {
                picture: InlinePicture::Media("rIdPng".into()),
                foot: Default::default(),
            },
        },
        InlineObjectInfo {
            at: jpg_at,
            width_px: 50.0,
            height_px: 20.0,
            kind: InlineObjectInfoKind::Image {
                picture: InlinePicture::Media("rIdJpg".into()),
                foot: Default::default(),
            },
        },
    ];
    let span = StyleSpan {
        start: 0,
        end: TEXT.len() as u32,
        px_size: 18.0,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    };
    let mut para = layout_paragraph(ParagraphConfig {
        text: TEXT,
        fonts: stack,
        spans: &[span],
        base_direction: ShapingDirection::Ltr,
        max_width: 451.0,
        line_height: 26.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 18.0,
        inline_objects: &objects,
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
        font_line: None,
        hyphenation: None,
        breaks: Default::default(),
    });
    para.source_paragraph_id = 0;
    PageBox {
        size: Size {
            width: 595.0,
            height: 842.0,
        },
        margins: Margins::uniform(72.0),
        scale: 1.0,
        blocks: vec![LayoutBlock::Paragraph(para)],
        header: None,
        footer: None,
        header_offset: 36.0,
        footer_offset: 36.0,
        footnotes: layout::NoteBand::default(),
        endnotes: layout::NoteBand::default(),
        hf_role: layout::HeaderRole::Default,
        page_number: 1,
        floats: vec![
            float(
                "rIdFloat",
                true,
                Point { x: 100.0, y: 400.0 },
                Size {
                    width: 120.0,
                    height: 80.0,
                },
                1,
            ),
            float(
                "rIdPng",
                false,
                Point { x: 300.0, y: 500.0 },
                Size {
                    width: 60.0,
                    height: 45.0,
                },
                2,
            ),
        ],
        decor: Default::default(),
    }
}

fn export(profile: PdfProfile) -> (Vec<u8>, PdfExportReport) {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let mut out = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        &media(),
        profile,
        &mut out,
    )
    .expect("export");
    (out, report)
}

/// One parsed indirect object: its dictionary text and raw stream bytes.
struct Obj {
    num: u32,
    dict: String,
    stream: Option<Vec<u8>>,
}

fn find(h: &[u8], n: &[u8], from: usize) -> Option<usize> {
    h.get(from..)?
        .windows(n.len())
        .position(|w| w == n)
        .map(|p| p + from)
}

/// Minimal structural parser for `pdf-writer` output: every `N 0 obj` …
/// `endobj`, with the stream body sliced by its `/Length`.
fn objects(pdf: &[u8]) -> Vec<Obj> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = find(pdf, b" 0 obj\n", i) {
        let line_start = pdf[..p]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |q| q + 1);
        let num: u32 = std::str::from_utf8(&pdf[line_start..p])
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let body = p + b" 0 obj\n".len();
        let end = find(pdf, b"endobj", body).unwrap();
        let (dict, stream) = match find(pdf, b"\nstream\n", body).filter(|&s| s < end) {
            Some(s) => {
                let dict = String::from_utf8_lossy(&pdf[body..s]).into_owned();
                let len: usize = dict_int(&dict, "/Length").unwrap() as usize;
                let data = pdf[s + 8..s + 8 + len].to_vec();
                (dict, Some(data))
            }
            None => (String::from_utf8_lossy(&pdf[body..end]).into_owned(), None),
        };
        out.push(Obj { num, dict, stream });
        i = end;
    }
    out
}

fn dict_int(dict: &str, key: &str) -> Option<i64> {
    let p = dict.find(&format!("{key} "))? + key.len() + 1;
    dict[p..]
        .split(|c: char| !c.is_ascii_digit() && c != '-')
        .next()?
        .parse()
        .ok()
}

fn inflate(z: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(z)
        .read_to_end(&mut out)
        .expect("inflate");
    out
}

fn images(objs: &[Obj]) -> Vec<&Obj> {
    objs.iter()
        .filter(|o| o.dict.contains("/Subtype /Image"))
        .collect()
}

/// The six `cm` operands immediately before `/<name> Do`, every
/// occurrence in stream order.
fn placements(content: &str, name: &str) -> Vec<[f32; 6]> {
    let needle = format!("cm\n/{name} Do");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = content[from..].find(&needle).map(|q| q + from) {
        let line_start = content[..p].rfind('\n').map_or(0, |q| q + 1);
        let nums: Vec<f32> = content[line_start..p]
            .split_whitespace()
            .map(|t| t.parse().unwrap())
            .collect();
        out.push(nums.try_into().expect("six cm operands"));
        from = p + needle.len();
    }
    out
}

fn page_content(objs: &[Obj]) -> String {
    /* The page's content stream is the only non-image FlateDecode stream
    whose inflated bytes open a text object. */
    objs.iter()
        .filter(|o| {
            o.stream.is_some() && !o.dict.contains("/Subtype") && !o.dict.contains("/Length1")
        })
        .map(|o| String::from_utf8_lossy(&inflate(o.stream.as_ref().unwrap())).into_owned())
        .find(|s| s.contains("BT"))
        .expect("page content stream")
}

/// Absolute layout-space (x, baseline) of the inline object whose glyph
/// carries `rel`, walked exactly as the scene / PDF emitters do.
fn inline_rect(page: &PageBox, rel: &str) -> (f32, f32, f32, f32) {
    let LayoutBlock::Paragraph(para) = &page.blocks[0] else {
        unreachable!()
    };
    for line in &para.lines {
        let mut pen = 0.0;
        for run in &line.runs {
            for g in &run.glyphs {
                if g.inline_picture.as_ref().and_then(InlinePicture::media_key) == Some(rel) {
                    let x = page.margins.left + para.origin.x + line.origin.x + pen;
                    let baseline = page.margins.top + para.origin.y + line.origin.y + line.baseline;
                    return (x, baseline, g.x_advance, g.inline_object_height);
                }
                pen += g.x_advance;
            }
        }
    }
    panic!("no inline object {rel}");
}

#[test]
fn three_media_parts_become_three_deduplicated_xobjects() {
    let (pdf, report) = export(PdfProfile::Plain);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(
        report.images_embedded, 3,
        "PNG reused by the in-front float is written once"
    );
    let objs = objects(&pdf);
    let imgs = images(&objs);
    /* 3 images + the PNG's soft mask. */
    assert_eq!(imgs.len(), 4);
    assert_eq!(imgs.iter().filter(|o| o.dict.contains("/SMask")).count(), 1);
}

#[test]
fn png_pixels_and_soft_mask_round_trip() {
    let (pdf, _) = export(PdfProfile::Plain);
    let objs = objects(&pdf);
    let png_obj = images(&objs)
        .into_iter()
        .find(|o| o.dict.contains("/SMask"))
        .expect("PNG XObject");
    assert_eq!(dict_int(&png_obj.dict, "/Width"), Some(PNG_W as i64));
    assert_eq!(dict_int(&png_obj.dict, "/Height"), Some(PNG_H as i64));
    assert!(png_obj.dict.contains("/FlateDecode"));
    assert!(png_obj.dict.contains("/DeviceRGB"));
    assert_eq!(dict_int(&png_obj.dict, "/BitsPerComponent"), Some(8));
    let rgb = inflate(png_obj.stream.as_ref().unwrap());
    assert_eq!(rgb.len(), (PNG_W * PNG_H * 3) as usize);
    /* Pixel probe: (x=3, y=2) = (30, 40, 99). */
    let at = ((2 * PNG_W + 3) * 3) as usize;
    assert_eq!(&rgb[at..at + 3], &[30, 40, 99]);

    let smask_num = dict_int(&png_obj.dict, "/SMask").unwrap() as u32;
    let mask = objs
        .iter()
        .find(|o| o.num == smask_num)
        .expect("SMask object");
    assert!(mask.dict.contains("/DeviceGray"));
    assert!(!mask.dict.contains("/SMask"), "a soft mask carries no mask");
    let alpha = inflate(mask.stream.as_ref().unwrap());
    assert_eq!(alpha.len(), (PNG_W * PNG_H) as usize);
    assert_eq!(&alpha[..4], &[255; 4]);
    assert!(alpha[4..].iter().all(|&a| a == 64));
}

#[test]
fn jpegs_pass_through_as_dct_with_sof_dimensions() {
    let (pdf, _) = export(PdfProfile::Plain);
    let objs = objects(&pdf);
    let dct: Vec<&Obj> = images(&objs)
        .into_iter()
        .filter(|o| o.dict.contains("/DCTDecode"))
        .collect();
    assert_eq!(dct.len(), 2);
    let rgb = dct.iter().find(|o| o.dict.contains("/DeviceRGB")).unwrap();
    assert_eq!(
        (
            dict_int(&rgb.dict, "/Width"),
            dict_int(&rgb.dict, "/Height")
        ),
        (Some(16), Some(8))
    );
    assert_eq!(rgb.stream.as_deref(), Some(jpeg(16, 8, 3).as_slice()));
    let gray = dct.iter().find(|o| o.dict.contains("/DeviceGray")).unwrap();
    assert_eq!(
        (
            dict_int(&gray.dict, "/Width"),
            dict_int(&gray.dict, "/Height")
        ),
        (Some(24), Some(12))
    );
    assert_eq!(gray.stream.as_deref(), Some(jpeg(24, 12, 1).as_slice()));
}

/// Issue #192 — the page with a photo in the four inks of a printing house.
pub(super) fn four_inks(profile: PdfProfile) -> Vec<u8> {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let mut media = media();
    media.get_mut("rIdJpg").expect("a photo").data = jpeg(16, 8, 4).into();
    let mut pdf = Vec::new();
    let options = PdfExportOptions::new(profile);
    let semantics = PdfSemantics::default();
    let pages = std::slice::from_ref(&page);
    let report = export_pdf_document(
        pages,
        &stack,
        &[TEXT],
        &media,
        &semantics,
        options,
        &mut pdf,
    );
    assert_eq!(report.expect("export").images_embedded, 3, "{profile:?}");
    pdf
}

/// It is in every kind of PDF, its file as it is.
#[test]
fn a_photo_in_four_inks_is_in_every_pdf() {
    for profile in [
        PdfProfile::Plain,
        PdfProfile::A1b,
        PdfProfile::A2u,
        PdfProfile::X3,
        PdfProfile::Ua1,
    ] {
        let pdf = four_inks(profile);
        let objs = objects(&pdf);
        let photo = images(&objs)
            .into_iter()
            .find(|o| o.stream.as_deref() == Some(jpeg(16, 8, 4).as_slice()))
            .unwrap_or_else(|| panic!("{profile:?}: the photo is missing"));
        let all = test_support::searchable_text(&pdf);
        let plain = profile == PdfProfile::Plain;
        assert_eq!(photo.dict.contains("/DeviceCMYK"), plain, "{profile:?}");
        assert_eq!(all.contains("/DeviceCMYK"), plain, "{profile:?}");
        assert_eq!(all.contains("/DeviceN"), !plain, "{profile:?}");
        let refers = dict_int(&photo.dict, "/ColorSpace").is_some();
        assert_eq!(refers, !plain, "{profile:?}: {}", photo.dict);
    }
    /* A file without one has nothing of it. */
    let (pdf, _) = export(PdfProfile::A2u);
    assert!(!test_support::searchable_text(&pdf).contains("/DeviceN"));
}

/// The inks turned into light: no ink is white, black covers all.
#[test]
fn the_inks_look_as_in_the_browser() {
    let run = |inks: [f32; 4]| {
        let mut st = inks.to_vec();
        let code = std::str::from_utf8(LIGHT_OF_INKS).expect("text");
        for word in code.trim_matches(['{', '}']).split_whitespace() {
            let mut pop = || st.pop().expect("a number");
            match word {
                "exch" => {
                    let (b, a) = (pop(), pop());
                    st.extend([b, a]);
                }
                "sub" => {
                    let (b, a) = (pop(), pop());
                    st.push(a - b);
                }
                "mul" => {
                    let (b, a) = (pop(), pop());
                    st.push(a * b);
                }
                "index" => {
                    let back = pop() as usize;
                    st.push(st[st.len() - 1 - back]);
                }
                "roll" => {
                    let (by, of) = (pop() as usize, pop() as usize);
                    let from = st.len() - of;
                    st[from..].rotate_right(by);
                }
                "pop" => {
                    pop();
                }
                number => st.push(number.parse().expect("a number")),
            }
        }
        st
    };
    assert_eq!(run([0.0; 4]), [1.0; 3]);
    assert_eq!(run([0.3, 0.6, 0.9, 1.0]), [0.0; 3]);
    assert_eq!(run([1.0, 0.0, 0.0, 0.0]), [0.0, 1.0, 1.0]);
    assert_eq!(run([0.0, 0.0, 0.5, 0.5]), [0.5, 0.5, 0.25]);
}

#[test]
fn images_land_at_layout_rects_with_float_z_order() {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let (pdf, _) = export(PdfProfile::Plain);
    let objs = objects(&pdf);
    let content = page_content(&objs);
    /* Resource names follow first-seen paint-walk order: inline PNG,
    inline JPEG, then the floating JPEG. */
    let close = |a: [f32; 6], b: [f32; 6]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01);

    let (x, baseline, w, h) = inline_rect(&page, "rIdPng");
    assert_eq!((w, h), (40.0, 30.0));
    let png = placements(&content, "Im0");
    assert_eq!(png.len(), 2, "inline + in-front float share Im0");
    assert!(
        close(png[0], [w, 0.0, 0.0, h, x, 842.0 - baseline]),
        "{:?}",
        png[0]
    );
    /* In-front float: bottom-left = (300, 842 - (500 + 45)). */
    assert!(
        close(png[1], [60.0, 0.0, 0.0, 45.0, 300.0, 297.0]),
        "{:?}",
        png[1]
    );

    let (x, baseline, w, h) = inline_rect(&page, "rIdJpg");
    let jpg = placements(&content, "Im1");
    assert_eq!(jpg.len(), 1);
    assert!(
        close(jpg[0], [w, 0.0, 0.0, h, x, 842.0 - baseline]),
        "{:?}",
        jpg[0]
    );

    let fl = placements(&content, "Im2");
    assert_eq!(fl.len(), 1);
    assert!(
        close(fl[0], [120.0, 0.0, 0.0, 80.0, 100.0, 362.0]),
        "{:?}",
        fl[0]
    );

    /* z-order: behindDoc before any text, in-front after all text. */
    let first_bt = content.find("BT").unwrap();
    let last_et = content.rfind("ET").unwrap();
    assert!(content.find("/Im2 Do").unwrap() < first_bt);
    assert!(content.rfind("/Im0 Do").unwrap() > last_et);

    /* Every page names exactly the XObjects it uses. */
    let page_obj = objs
        .iter()
        .find(|o| o.dict.contains("/Type /Page\n"))
        .unwrap();
    for name in ["/Im0", "/Im1", "/Im2"] {
        assert!(
            page_obj.dict.contains(name),
            "{name} missing from page resources"
        );
    }
}

#[test]
fn inline_image_glyphs_are_not_shown_as_text() {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let LayoutBlock::Paragraph(para) = &page.blocks[0] else {
        unreachable!()
    };
    let shown_glyphs = para
        .lines
        .iter()
        .flat_map(|l| &l.runs)
        .flat_map(|r| &r.glyphs)
        .filter(|g| g.inline_picture.is_none() && g.float.is_none())
        .count();
    let (pdf, _) = export(PdfProfile::Plain);
    let content = page_content(&objects(&pdf));
    assert_eq!(content.matches(" Tj").count(), shown_glyphs);
}

#[test]
fn pdfa1b_and_x3_flatten_alpha_and_carry_no_soft_mask() {
    for profile in [PdfProfile::A1b, PdfProfile::X3] {
        let (pdf, report) = export(profile);
        assert_eq!(report.images_embedded, 3);
        assert!(
            find(&pdf, b"/SMask", 0).is_none(),
            "{profile:?} must not carry /SMask"
        );
        let objs = objects(&pdf);
        let imgs = images(&objs);
        assert_eq!(imgs.len(), 3);
        let png_obj = imgs
            .iter()
            .find(|o| o.dict.contains("/FlateDecode"))
            .unwrap();
        let rgb = inflate(png_obj.stream.as_ref().unwrap());
        /* Row 0 is opaque — unchanged; (3, 2) at alpha 64 over white. */
        assert_eq!(&rgb[0..3], &[0, 0, 99]);
        let at = ((2 * PNG_W + 3) * 3) as usize;
        let expect: Vec<u8> = [30u8, 40, 99]
            .iter()
            .map(|&c| image::flatten(c, 64, 255))
            .collect();
        assert_eq!(&rgb[at..at + 3], expect.as_slice());
        /* PDF/A-1 also bans JPX and interpolation. */
        assert!(find(&pdf, b"/JPXDecode", 0).is_none());
        assert!(find(&pdf, b"/Interpolate", 0).is_none());
    }
}

/// `page-marks` F8: on a coloured page the paper shows through a picture's
/// clear pixels, not a white box; a washed-out one shows it too, however dark.
#[test]
fn a_flattened_picture_on_a_coloured_page_shows_the_page() {
    const PAPER: [u8; 3] = [250, 230, 190];
    let stack = liberation_stack();
    let mut page = image_page(&stack);
    page.decor.background = Some(PAPER);
    page.floats[1].framing.washout = true;
    let mut m = media();
    m.get_mut("rIdPng").unwrap().data = make_png(1, 1, png::ColorType::Rgba, &[0, 0, 0, 0]).into();
    let clear_pixels = |profile, background| {
        let mut pdf = Vec::new();
        export_pdf_document(
            std::slice::from_ref(&page),
            &stack,
            &[TEXT],
            &m,
            &PdfSemantics::default(),
            PdfExportOptions::new(profile).with_page_background(background),
            &mut pdf,
        )
        .expect("export");
        let objs = objects(&pdf);
        [0, 1].map(|nth| {
            let img = base_image(&objs, 1, 1, nth);
            assert!(!img.dict.contains("/Decode"));
            inflate(img.stream.as_ref().unwrap())
        })
    };
    for profile in [PdfProfile::A1b, PdfProfile::X3] {
        assert_eq!(clear_pixels(profile, true), [PAPER; 2]);
        assert_eq!(clear_pixels(profile, false), [[255; 3]; 2]);
    }
}

/// Issue #1033 — Word's washout in a PDF: the samples of a picture we pack are
/// the colours Word shows, a JPEG keeps its bytes and is paled by its
/// `/Decode`; both are image objects beside the picture as it is.
#[test]
fn a_washed_out_picture_has_the_colours_of_word() {
    let stack = liberation_stack();
    let mut m = media();
    let file = [
        0, 0, 0, 255, 0xC0, 0, 0, 255, 0x1F, 0x77, 0xB4, 255, 0, 0, 0, 128,
    ];
    m.get_mut("rIdPng").unwrap().data = make_png(4, 1, png::ColorType::Rgba, &file).into();
    let mut page = image_page(&stack);
    for (i, key) in ["rIdPng", "rIdJpg"].into_iter().enumerate() {
        let mut f = page.floats[1].clone();
        f.rel_id = key.into();
        f.framing.washout = true;
        f.origin.y += 60.0 * i as f32;
        page.floats.push(f);
    }
    let pale = [205, 205, 205, 255, 205, 205, 0xD6, 0xF0, 255];
    for profile in [PdfProfile::A2u, PdfProfile::A1b] {
        let mut pdf = Vec::new();
        let page = std::slice::from_ref(&page);
        export_pdf_with_media(page, &stack, &[TEXT], &m, profile, &mut pdf).expect("export");
        let objs = objects(&pdf);
        let samples = |nth| inflate(base_image(&objs, 4, 1, nth).stream.as_ref().unwrap());
        assert_ne!(samples(0)[..9], pale);
        assert_eq!(samples(1)[..9], pale);
        let half = if profile == PdfProfile::A2u { 205 } else { 230 };
        assert_eq!(samples(1)[9..], [half; 3], "{profile:?}");
        let jpegs = images(&objs).into_iter();
        let jpegs: Vec<_> = jpegs.filter(|o| o.dict.contains("/DCTDecode")).collect();
        let paled = "/Decode [0.8039216 1.1039217 0.8039216 1.1039217 0.8039216 1.1039217]";
        let decoded: Vec<_> = jpegs.iter().filter(|o| o.dict.contains(paled)).collect();
        assert_eq!(
            decoded.len(),
            1,
            "{:?}",
            jpegs.iter().map(|o| &o.dict).collect::<Vec<_>>()
        );
        assert_eq!(
            decoded[0].stream.as_deref(),
            Some(m["rIdJpg"].data.as_slice())
        );
    }
}

#[test]
fn pdfa2u_keeps_the_soft_mask() {
    let (pdf, report) = export(PdfProfile::A2u);
    assert_eq!(report.images_embedded, 3);
    let objs = objects(&pdf);
    assert_eq!(images(&objs).len(), 4);
    assert!(find(&pdf, b"/SMask", 0).is_some());
}

#[test]
fn missing_and_unsupported_media_warn_and_paint_nothing() {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let mut m = media();
    m.remove("rIdJpg");
    m.insert(
        "rIdFloat".into(),
        ImageBlob {
            content_type: "image/x-wmf".into(),
            data: vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0].into(),
        },
    );
    let mut pdf = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        &m,
        PdfProfile::Plain,
        &mut pdf,
    )
    .expect("export still succeeds");
    assert_eq!(report.images_embedded, 1);
    assert_eq!(
        report.warnings,
        vec![
            PdfWarning::ImageSkipped {
                rel_id: "rIdJpg".into(),
                reason: ImageSkipReason::MissingMedia,
            },
            PdfWarning::ImageSkipped {
                rel_id: "rIdFloat".into(),
                reason: ImageSkipReason::UnsupportedFormat { format: "WMF" },
            },
        ]
    );
    let content = page_content(&objects(&pdf));
    assert_eq!(
        content.matches(" Do").count(),
        2,
        "PNG inline + in-front only"
    );
}

#[test]
fn image_free_documents_are_byte_identical() {
    let stack = liberation_stack();
    let mut page = image_page(&stack);
    page.floats.clear();
    /* Plain `export_pdf` (no media) vs. the media-aware path with a media
    map the page never references. Every profile. */
    let plain_page = {
        let span_len = "Hello world".len() as u32;
        let mut p = page.clone();
        let para = layout_paragraph(ParagraphConfig {
            text: "Hello world",
            fonts: &stack,
            spans: &[StyleSpan {
                start: 0,
                end: span_len,
                px_size: 18.0,
                color: [0, 0, 0, 255],
                bold: false,
                italic: false,
                underline: engine::UnderlineStyle::None,
                strike: false,
                bg_color: None,
                font_family: None,
                caps_transform: false,
                baseline_shift_px: 0.0,
                cs: None,
                fx: Default::default(),
            }],
            base_direction: ShapingDirection::Ltr,
            max_width: 451.0,
            line_height: 26.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 18.0,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        p.blocks = vec![LayoutBlock::Paragraph(para)];
        p
    };
    for profile in [
        PdfProfile::Plain,
        PdfProfile::A1b,
        PdfProfile::A2u,
        PdfProfile::X3,
    ] {
        let mut a = Vec::new();
        export_pdf(
            std::slice::from_ref(&plain_page),
            &stack,
            &["Hello world"],
            profile,
            &mut a,
        )
        .unwrap();
        let mut b = Vec::new();
        let report = export_pdf_with_media(
            std::slice::from_ref(&plain_page),
            &stack,
            &["Hello world"],
            &media(),
            profile,
            &mut b,
        )
        .unwrap();
        assert_eq!(a, b, "{profile:?}");
        assert_eq!(report, PdfExportReport::default());
        assert!(find(&a, b"/XObject", 0).is_none());
    }
}

#[test]
fn shared_image_across_pages_is_embedded_once() {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let pages = vec![page.clone(), page];
    let mut pdf = Vec::new();
    let report =
        export_pdf_with_media(&pages, &stack, &[TEXT], &media(), PdfProfile::A2u, &mut pdf)
            .unwrap();
    assert_eq!(report.images_embedded, 3);
    assert_eq!(images(&objects(&pdf)).len(), 4);
}

/// Issue #197 — floats anchored in a text-box story (a picture in the
/// box, and a picture in a box nested in it) are embedded and placed at
/// the parent's content origin + their content-relative offset.
#[test]
fn pictures_in_text_box_stories_are_embedded_and_placed() {
    let stack = liberation_stack();
    let mut page = image_page(&stack);
    page.floats.clear();
    let frame = |floats: Vec<FloatBox>| layout::TextBoxFrame {
        source: layout::TextBoxGlyph {
            story: Arc::new(engine::TextBoxStory::default()),
            key: 0,
            insets: [10.0, 5.0, 10.0, 5.0],
            v_align: engine::TextBoxVAlign::Top,
            fill: None,
            outline: None,
            inline: false,
            note_anchors: Vec::new(),
            text_color: None,
            ground: None,
        },
        blocks: Vec::new(),
        floats,
    };
    let pic = |rel: &str, x: f32, y: f32| {
        float(
            rel,
            false,
            Point { x, y },
            Size {
                width: 40.0,
                height: 25.0,
            },
            1,
        )
    };
    let mut inner = float(
        "",
        false,
        Point { x: 100.0, y: 60.0 },
        Size {
            width: 80.0,
            height: 60.0,
        },
        2,
    );
    inner.text_box = Some(Box::new(frame(vec![pic("rIdJpg", 3.0, 4.0)])));
    let mut outer = float(
        "",
        false,
        Point { x: 50.0, y: 100.0 },
        Size {
            width: 220.0,
            height: 150.0,
        },
        1,
    );
    outer.text_box = Some(Box::new(frame(vec![pic("rIdFloat", 20.0, 30.0), inner])));
    page.floats.push(outer);
    let mut pdf = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        &media(),
        PdfProfile::Plain,
        &mut pdf,
    )
    .expect("export");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(
        report.images_embedded, 3,
        "the nested picture reuses the inline JPEG"
    );
    let objs = objects(&pdf);
    let content = page_content(&objs);
    let close = |a: [f32; 6], b: [f32; 6]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01);
    /* Paint-walk order names the inline PNG Im0, inline JPEG Im1, then
    the story picture (rIdFloat) Im2; the nested picture reuses Im1. */
    /* Outer content origin (60, 105) + (20, 30): bottom-left y =
    842 - (135 + 25). */
    let fl = placements(&content, "Im2");
    assert_eq!(fl.len(), 1);
    assert!(
        close(fl[0], [40.0, 0.0, 0.0, 25.0, 80.0, 682.0]),
        "{:?}",
        fl[0]
    );
    /* Nested content origin = (60 + 100 + 10, 105 + 60 + 5) = (170, 170)
    + (3, 4): bottom-left y = 842 - (174 + 25). */
    let nested = placements(&content, "Im1");
    assert_eq!(nested.len(), 2, "inline JPEG + nested story picture");
    assert!(
        close(nested[1], [40.0, 0.0, 0.0, 25.0, 173.0, 643.0]),
        "{:?}",
        nested[1]
    );
}

/* ---- Issue #189: GIF + WebP reach the PDF like PNG ------------------- */

/// The fixture page's three relationships re-pointed at a GIF (palette +
/// transparent index, 3×2), a lossless WebP with alpha (3×2) and a lossy
/// WebP with an alpha plane (4×4).
#[cfg(all(feature = "gif", feature = "webp"))]
fn gif_webp_media() -> HashMap<String, ImageBlob> {
    use super::image::test_images::{WEBP_LOSSY_ALPHA_4X4_BLUE, gif, webp_lossless_rgba};
    /* Red, green, blue, white; index 2 transparent. */
    let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let lossless = [
        255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, //
        10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 64,
    ];
    let mut m = HashMap::new();
    m.insert(
        "rIdPng".to_string(),
        ImageBlob {
            content_type: "image/gif".into(),
            data: gif(3, 2, &palette, 0, 0, 3, 2, &[0, 1, 2, 3, 2, 0], Some(2)).into(),
        },
    );
    m.insert(
        "rIdJpg".to_string(),
        ImageBlob {
            content_type: "image/webp".into(),
            data: webp_lossless_rgba(3, 2, &lossless).into(),
        },
    );
    m.insert(
        "rIdFloat".to_string(),
        ImageBlob {
            content_type: "image/webp".into(),
            data: WEBP_LOSSY_ALPHA_4X4_BLUE.to_vec().into(),
        },
    );
    m
}

#[cfg(all(feature = "gif", feature = "webp"))]
fn export_gif_webp(profile: PdfProfile) -> (Vec<u8>, PdfExportReport) {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let mut out = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        &gif_webp_media(),
        profile,
        &mut out,
    )
    .expect("export");
    (out, report)
}

/// The `nth` base (non-mask) RGB image XObject of the given size.
fn base_image(objs: &[Obj], w: i64, h: i64, nth: usize) -> &Obj {
    images(objs)
        .into_iter()
        .filter(|o| o.dict.contains("/DeviceRGB"))
        .filter(|o| {
            dict_int(&o.dict, "/Width") == Some(w) && dict_int(&o.dict, "/Height") == Some(h)
        })
        .nth(nth)
        .expect("image XObject")
}

#[cfg(all(feature = "gif", feature = "webp"))]
fn soft_mask_of(objs: &[Obj], img: &Obj) -> Vec<u8> {
    let num = dict_int(&img.dict, "/SMask").expect("/SMask") as u32;
    let mask = objs.iter().find(|o| o.num == num).expect("mask object");
    assert!(mask.dict.contains("/DeviceGray"));
    inflate(mask.stream.as_ref().unwrap())
}

#[cfg(all(feature = "gif", feature = "webp"))]
#[test]
fn gif_and_webp_embed_as_flate_xobjects_with_soft_masks() {
    let (pdf, report) = export_gif_webp(PdfProfile::Plain);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(report.images_embedded, 3);
    let objs = objects(&pdf);
    /* 3 images, each with transparency → 3 soft masks. */
    assert_eq!(images(&objs).len(), 6);
    assert_eq!(
        images(&objs)
            .iter()
            .filter(|o| o.dict.contains("/SMask"))
            .count(),
        3
    );
    for o in images(&objs) {
        assert!(o.dict.contains("/FlateDecode"), "{}", o.dict);
        assert_eq!(dict_int(&o.dict, "/BitsPerComponent"), Some(8));
    }

    /* GIF (first 3×2 RGB image in resource order): opaque red at (0,0),
    white at (0,1); alpha 0 on the transparent index. */
    let gif = base_image(&objs, 3, 2, 0);
    let rgb = inflate(gif.stream.as_ref().unwrap());
    assert_eq!(rgb.len(), 18);
    assert_eq!(&rgb[0..3], &[255, 0, 0]);
    assert_eq!(&rgb[9..12], &[255, 255, 255]);
    assert_eq!(soft_mask_of(&objs, gif), vec![255, 255, 0, 255, 0, 255]);

    /* Lossless WebP: bit-exact samples, alpha 128 / 0 / 64 in the mask. */
    let webp = base_image(&objs, 3, 2, 1);
    let rgb = inflate(webp.stream.as_ref().unwrap());
    assert_eq!(&rgb[9..18], &[10, 20, 30, 40, 50, 60, 70, 80, 90]);
    assert_eq!(soft_mask_of(&objs, webp), vec![255, 128, 0, 255, 255, 64]);

    /* Lossy WebP 4×4: top half opaque blue, bottom half clear. */
    let lossy = base_image(&objs, 4, 4, 0);
    let rgb = inflate(lossy.stream.as_ref().unwrap());
    assert_eq!(rgb.len(), 48);
    assert!(rgb[2] > 150 && rgb[0] < 80, "{:?}", &rgb[0..3]);
    let alpha = soft_mask_of(&objs, lossy);
    assert!(alpha[..8].iter().all(|&a| a == 255));
    assert!(alpha[8..].iter().all(|&a| a == 0));

    /* Every placement is painted (inline GIF + in-front GIF float, inline
    WebP, floating WebP). */
    let content = page_content(&objs);
    assert_eq!(content.matches(" Do").count(), 4);
}

#[cfg(all(feature = "gif", feature = "webp"))]
#[test]
fn gif_and_webp_flatten_on_white_under_pdfa1b_and_x3() {
    for profile in [PdfProfile::A1b, PdfProfile::X3] {
        let (pdf, report) = export_gif_webp(profile);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(report.images_embedded, 3);
        assert!(find(&pdf, b"/SMask", 0).is_none(), "{profile:?}");
        /* The tools/pdf-validate structural markers these profiles gate on. */
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(find(&pdf, b"/OutputIntent", 0).is_some());
        assert!(find(&pdf, b"/DestOutputProfile", 0).is_some());
        assert!(find(&pdf, b"/JPXDecode", 0).is_none());
        assert!(pdf.trim_ascii_end().ends_with(b"%%EOF"));
        let objs = objects(&pdf);
        assert_eq!(images(&objs).len(), 3);

        let gif = inflate(base_image(&objs, 3, 2, 0).stream.as_ref().unwrap());
        assert_eq!(
            gif,
            vec![
                255, 0, 0, 0, 255, 0, 255, 255, 255, //
                255, 255, 255, 255, 255, 255, 255, 0, 0,
            ]
        );
        let webp = inflate(base_image(&objs, 3, 2, 1).stream.as_ref().unwrap());
        assert_eq!(&webp[6..9], &[255, 255, 255], "alpha 0 → white");
        let expect: Vec<u8> = [70u8, 80, 90]
            .iter()
            .map(|&c| image::flatten(c, 64, 255))
            .collect();
        assert_eq!(&webp[15..18], expect.as_slice());
        let lossy = inflate(base_image(&objs, 4, 4, 0).stream.as_ref().unwrap());
        assert!(lossy[24..].iter().all(|&v| v == 255), "clear rows → white");
    }
}

#[cfg(all(feature = "gif", feature = "webp"))]
#[test]
fn corrupt_gif_and_webp_warn_and_paint_nothing() {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let mut m = gif_webp_media();
    let gif = m["rIdPng"].data.clone();
    m.get_mut("rIdPng").unwrap().data = gif[..gif.len() / 2].to_vec().into();
    m.get_mut("rIdFloat").unwrap().data = b"RIFF\0\0\0\0WEBPjunk".to_vec().into();
    let mut pdf = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        &m,
        PdfProfile::A2u,
        &mut pdf,
    )
    .expect("export still succeeds");
    assert_eq!(report.images_embedded, 1, "only the lossless WebP");
    let skipped: Vec<&str> = report
        .warnings
        .iter()
        .map(|w| match w {
            PdfWarning::ImageSkipped {
                rel_id,
                reason: ImageSkipReason::Malformed { .. },
            } => rel_id.as_str(),
            other => panic!("unexpected warning {other:?}"),
        })
        .collect();
    assert_eq!(skipped, vec!["rIdPng", "rIdFloat"]);
}

/* ---- Issue #207: BMP + TIFF end-to-end embed ------------------------- */

#[test]
fn bmp_embeds_as_a_flate_xobject() {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let mut m = media();
    let bmp_px: [u8; 12] = [
        0, 0, 255, 0, 255, 0, // BGR row 0 (top): red, green
        255, 0, 0, 0, 255, 255, // BGR row 1 (bottom): blue, yellow
    ];
    m.insert(
        "rIdFloat".into(),
        ImageBlob {
            content_type: "image/bmp".into(),
            data: super::image::test_images::bmp(2, 2, 24, 3, None, &bmp_px, false).into(),
        },
    );
    let mut pdf = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        &m,
        PdfProfile::Plain,
        &mut pdf,
    )
    .expect("export still succeeds");
    assert_eq!(report.images_embedded, 3, "png + jpeg + bmp, all distinct");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let objs = objects(&pdf);
    /* 3 XObjects + the base PNG fixture's own `/SMask` (it carries partial
    alpha; the BMP itself is opaque and gets none). */
    assert_eq!(images(&objs).len(), 4);
}

#[cfg(feature = "tiff")]
#[test]
fn tiff_embeds_as_a_flate_xobject() {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let mut m = media();
    let rgb_px: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    m.insert(
        "rIdFloat".into(),
        ImageBlob {
            content_type: "image/tiff".into(),
            data: super::image::test_images::tiff_rgb8(2, 2, &rgb_px).into(),
        },
    );
    let mut pdf = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        &m,
        PdfProfile::Plain,
        &mut pdf,
    )
    .expect("export still succeeds");
    assert_eq!(report.images_embedded, 3, "png + jpeg + tiff, all distinct");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let objs = objects(&pdf);
    /* 3 XObjects + the base PNG fixture's own `/SMask` (it carries partial
    alpha; the TIFF itself is opaque and gets none). */
    assert_eq!(images(&objs).len(), 4);
}

/* ================================================================
Issue #710 — pictures are prepared, compressed and dropped one at a
time, and the export's aggregate budgets end in a typed skip.
================================================================ */

/// [`image_page`] with every picture a DISTINCT `w`×`h` PNG (no dedup).
fn distinct_png_media(w: u32, h: u32) -> HashMap<String, ImageBlob> {
    let mut m = HashMap::new();
    for (i, rel) in ["rIdPng", "rIdJpg", "rIdFloat"].into_iter().enumerate() {
        let px: Vec<u8> = (0..w * h)
            .flat_map(|p| [(p % 251) as u8, i as u8 * 60, 7, 255])
            .collect();
        m.insert(
            rel.to_string(),
            ImageBlob {
                content_type: "image/png".into(),
                data: make_png(w, h, png::ColorType::Rgba, &px).into(),
            },
        );
    }
    m
}

fn export_with_budgets(
    budgets: Option<(u64, u64)>,
    media: &HashMap<String, ImageBlob>,
) -> (Vec<u8>, PdfExportReport) {
    let stack = liberation_stack();
    let page = image_page(&stack);
    image::BUDGET_OVERRIDE.with(|b| b.set(budgets));
    let mut out = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        media,
        PdfProfile::Plain,
        &mut out,
    );
    image::BUDGET_OVERRIDE.with(|b| b.set(None));
    (out, report.expect("export"))
}

fn budget_skips(report: &PdfExportReport) -> Vec<(String, ExportImageBudget)> {
    report
        .warnings
        .iter()
        .filter_map(|w| match w {
            PdfWarning::ImageSkipped {
                rel_id,
                reason: ImageSkipReason::ExportBudgetExhausted { budget },
            } => Some((rel_id.clone(), *budget)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_decoded_pixel_budget_skips_the_pictures_past_it() {
    let media = distinct_png_media(10, 10);
    let (full, report) = export_with_budgets(None, &media);
    assert_eq!(report.images_embedded, 3);
    assert!(budget_skips(&report).is_empty());
    /* Room for two 100-pixel pictures: the third decoded one is skipped,
    typed, and the export still succeeds. */
    let (pdf, report) = export_with_budgets(Some((250, u64::MAX)), &media);
    assert_eq!(report.images_embedded, 2);
    let skips = budget_skips(&report);
    assert_eq!(skips.len(), 1, "{:?}", report.warnings);
    assert_eq!(skips[0].1, ExportImageBudget::DecodedPixels);
    assert!(pdf.starts_with(b"%PDF-") && pdf.len() < full.len());
}

#[test]
fn the_embedded_byte_budget_skips_a_picture_that_would_cross_it() {
    let media = distinct_png_media(32, 32);
    let (_, report) = export_with_budgets(None, &media);
    assert_eq!(report.images_embedded, 3);
    let (_, report) = export_with_budgets(Some((u64::MAX, 1)), &media);
    assert_eq!(report.images_embedded, 0);
    let skips = budget_skips(&report);
    assert_eq!(skips.len(), 3, "{:?}", report.warnings);
    assert!(
        skips
            .iter()
            .all(|(_, b)| *b == ExportImageBudget::EmbeddedBytes)
    );
}

/// The budgets never refuse a JPEG for its pixels: `/DCTDecode` decodes
/// nothing, and the stream is the source file itself (no copy).
#[test]
fn a_jpeg_costs_no_decoded_pixels_and_embeds_its_own_bytes() {
    let (pdf, report) = export_with_budgets(Some((1, u64::MAX)), &media());
    /* The PNG (inline and as a float — one XObject) decodes: skipped.
    Both JPEGs pass through. */
    assert_eq!(report.images_embedded, 2, "{:?}", report.warnings);
    let skips = budget_skips(&report);
    assert_eq!(
        skips,
        vec![("rIdPng".to_string(), ExportImageBudget::DecodedPixels)]
    );
    let jpeg = &media()["rIdJpg"].data;
    assert!(
        pdf.windows(jpeg.len()).any(|w| w == jpeg.as_slice()),
        "the JPEG stream is the source file"
    );
}

/// The shipped budgets sit above what any openable package can need:
/// every picture of a 128 MiB package fits when it compresses like its
/// source (issue #710).
#[test]
fn the_shipped_budgets_fit_any_openable_package() {
    let package = 128 * 1024 * 1024;
    assert!(MAX_EXPORT_IMAGE_BYTES >= 2 * package);
    assert_eq!(MAX_EXPORT_IMAGE_PIXELS, 10 * MAX_IMAGE_PIXELS);
    assert_eq!(
        image::export_image_budgets(),
        (MAX_EXPORT_IMAGE_PIXELS, MAX_EXPORT_IMAGE_BYTES)
    );
}

/* ================================================================
Issue #711 — a tagged export reports its alt-less figures, and an
object-stream refusal falls back to the classic file.
================================================================ */

fn export_tagged() -> (Vec<u8>, PdfExportReport) {
    let stack = liberation_stack();
    let page = image_page(&stack);
    let mut out = Vec::new();
    let report = export_pdf_document(
        std::slice::from_ref(&page),
        &stack,
        &[TEXT],
        &media(),
        &PdfSemantics::default(),
        PdfExportOptions::new(PdfProfile::Ua1),
        &mut out,
    )
    .expect("export");
    (out, report)
}

#[test]
fn a_tagged_export_reports_every_figure_without_alt_text() {
    let (_, report) = export_tagged();
    let mut missing: Vec<&str> = report
        .warnings
        .iter()
        .filter_map(|w| match w {
            PdfWarning::FigureWithoutAlt { rel_id } => Some(rel_id.as_str()),
            _ => None,
        })
        .collect();
    missing.sort_unstable();
    assert_eq!(missing, ["rIdFloat", "rIdJpg", "rIdPng"]);
    /* Untagged: no figures, nothing to report. */
    let (_, report) = export(PdfProfile::A2u);
    assert!(
        !report
            .warnings
            .iter()
            .any(|w| matches!(w, PdfWarning::FigureWithoutAlt { .. }))
    );
}

#[test]
fn a_refused_object_stream_pack_keeps_the_classic_file() {
    let (packed, report) = export_tagged();
    assert!(find(&packed, b"/Type /ObjStm", 0).is_some());
    assert!(
        !report
            .warnings
            .iter()
            .any(|w| matches!(w, PdfWarning::ObjectStreamsSkipped { .. }))
    );
    objstm::REFUSE_PACK.with(|r| r.set(true));
    let (classic, report) = export_tagged();
    objstm::REFUSE_PACK.with(|r| r.set(false));
    assert!(find(&classic, b"/Type /ObjStm", 0).is_none());
    assert!(find(&classic, b"\nxref\n0 ", 0).is_some(), "classic table");
    assert!(classic.ends_with(b"%%EOF") || classic.ends_with(b"%%EOF\n"));
    assert!(
        report
            .warnings
            .iter()
            .any(|w| matches!(w, PdfWarning::ObjectStreamsSkipped { .. })),
        "{:?}",
        report.warnings
    );
}

/* ---- issue #191: crop, rotation, flips ---- */

/// The content stream of `page` exported untagged.
fn content_of(page: &PageBox) -> String {
    let stack = liberation_stack();
    let mut out = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(page),
        &stack,
        &[TEXT],
        &media(),
        PdfProfile::A2u,
        &mut out,
    )
    .expect("export");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    page_content(&objects(&out))
}

/// The `q ... Do Q` blocks that paint `name`-less images, in stream order:
/// the operator lines between `q` and the image's `Do`.
fn image_blocks(content: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut block: Vec<String> = Vec::new();
    for line in content.lines() {
        if line == "q" {
            block.clear();
        } else if line.ends_with(" Do") {
            out.push(std::mem::take(&mut block));
        } else {
            block.push(line.to_string());
        }
    }
    out
}

fn cm(line: &str) -> [f32; 6] {
    let nums = line.strip_suffix(" cm").expect("a cm line");
    let v: Vec<f32> = nums
        .split_whitespace()
        .map(|t| t.parse().expect("number"))
        .collect();
    v.try_into().expect("six operands")
}

/// Where a matrix takes the unit square's corners: bottom-left,
/// bottom-right, top-left (PDF space).
fn corners([a, b, c, d, e, f]: [f32; 6]) -> [(f32, f32); 3] {
    [(e, f), (e + a, f + b), (e + c, f + d)]
}

fn assert_corners(got: [f32; 6], want: [(f32, f32); 3], what: &str) {
    for (g, w) in corners(got).iter().zip(want) {
        assert!(
            (g.0 - w.0).abs() < 1e-3 && (g.1 - w.1).abs() < 1e-3,
            "{what}: {:?} != {want:?}",
            corners(got)
        );
    }
}

/// The page with its in-front float - the PNG at (300, 500) 60 x 45, so
/// x 300..360 and y 297..342 from the page's bottom - framed.
fn framed_page(framing: engine::ImageFraming) -> PageBox {
    let mut page = image_page(&liberation_stack());
    page.floats[1].framing = framing;
    page
}

/// The last image painted is the in-front float.
fn float_block(framing: engine::ImageFraming) -> Vec<String> {
    image_blocks(&content_of(&framed_page(framing)))
        .pop()
        .expect("float block")
}

/// An upright, whole picture writes what it always wrote: one `cm`, no clip.
#[test]
fn an_unframed_picture_is_one_matrix() {
    let block = float_block(engine::ImageFraming::default());
    assert_eq!(block.len(), 1, "{block:?}");
    assert_eq!(cm(&block[0]), [60.0, 0.0, 0.0, 45.0, 300.0, 297.0]);
}

/// A crop clips to the frame and places the WHOLE image: 25 % off the left
/// and right leaves the middle half, so the image is twice the frame's width
/// and starts half a frame to its left; 20 % off the bottom makes it 1.25
/// frames tall, hanging out below.
#[test]
fn a_cropped_picture_is_clipped_to_its_frame() {
    let block = float_block(engine::ImageFraming {
        crop: engine::ImageCrop {
            left: 25_000,
            top: 0,
            right: 25_000,
            bottom: 20_000,
        },
        ..Default::default()
    });
    assert_eq!(block.len(), 5, "{block:?}");
    assert_eq!(cm(&block[0]), [60.0, 0.0, 0.0, 45.0, 300.0, 297.0]);
    assert_eq!(block[1..4], ["0 0 1 1 re", "W", "n"]);
    assert_eq!(cm(&block[4]), [2.0, 0.0, 0.0, 1.25, -0.5, -0.25]);
}

/// A padding (negative) edge leaves the frame's outer part free: the image is
/// SMALLER than the frame.
#[test]
fn a_padded_picture_fills_only_part_of_its_frame() {
    let block = float_block(engine::ImageFraming {
        crop: engine::ImageCrop {
            left: -50_000,
            top: -100_000,
            right: -50_000,
            bottom: 0,
        },
        ..Default::default()
    });
    let m = cm(block.last().expect("image matrix"));
    assert_corners(m, [(0.25, 0.0), (0.75, 0.0), (0.25, 0.5)], "padding");
}

/// A quarter turn clockwise about the frame's centre (330, 319.5): the
/// image's bottom-left corner lands top-left, its top-left top-right.
#[test]
fn a_turned_picture_turns_clockwise_about_its_centre() {
    let turned = |framing: engine::ImageFraming| {
        let block = float_block(framing);
        assert_eq!(block.len(), 1, "{block:?}");
        cm(&block[0])
    };
    let quarter = engine::ImageFraming {
        rotation: 5_400_000,
        ..Default::default()
    };
    assert_corners(
        turned(quarter),
        [(307.5, 349.5), (307.5, 289.5), (352.5, 349.5)],
        "90 degrees",
    );
    /* Mirrored first: left and right swap, then the same turn. */
    assert_corners(
        turned(engine::ImageFraming {
            flip_h: true,
            ..quarter
        }),
        [(307.5, 289.5), (307.5, 349.5), (352.5, 289.5)],
        "mirrored, then 90 degrees",
    );
    assert_corners(
        turned(engine::ImageFraming {
            flip_v: true,
            ..Default::default()
        }),
        [(300.0, 342.0), (360.0, 342.0), (300.0, 297.0)],
        "upside down",
    );
}

/// A crop inside a turned frame turns with it; one that leaves nothing paints
/// nothing.
#[test]
fn crop_and_rotation_compose_and_an_empty_crop_paints_nothing() {
    let crop = engine::ImageCrop {
        left: 50_000,
        ..Default::default()
    };
    let block = float_block(engine::ImageFraming {
        crop,
        rotation: 5_400_000,
        ..Default::default()
    });
    assert_eq!(block.len(), 5, "{block:?}");
    assert_corners(
        cm(&block[0]),
        [(307.5, 349.5), (307.5, 289.5), (352.5, 349.5)],
        "the frame",
    );
    assert_eq!(cm(&block[4]), [2.0, 0.0, 0.0, 1.0, -1.0, 0.0]);

    let all = image_blocks(&content_of(&framed_page(Default::default()))).len();
    let empty = engine::ImageFraming {
        crop: engine::ImageCrop {
            left: 60_000,
            right: 60_000,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        image_blocks(&content_of(&framed_page(empty))).len(),
        all - 1
    );
}

/// An INLINE picture turned a quarter: the line reserves its bounding box and
/// the frame is centred in it, standing on the baseline.
#[test]
fn a_turned_inline_picture_paints_in_the_box_the_line_reserves() {
    let mut page = image_page(&liberation_stack());
    let framing = engine::ImageFraming {
        rotation: 5_400_000,
        ..Default::default()
    };
    let LayoutBlock::Paragraph(para) = &mut page.blocks[0] else {
        unreachable!()
    };
    let glyph = para.lines[0]
        .runs
        .iter_mut()
        .flat_map(|r| r.glyphs.iter_mut())
        .find(|g| g.inline_picture.as_ref().and_then(|p| p.media_key()) == Some("rIdPng"))
        .expect("inline picture");
    /* A 30 x 40 frame lying on its side fills the 40 x 30 box. */
    glyph.inline_picture = Some(InlinePicture::new(
        "rIdPng".into(),
        Size {
            width: 30.0,
            height: 40.0,
        },
        framing,
    ));
    (glyph.x_offset, glyph.y_offset) = (5.0, -5.0);
    let (x, baseline, w, h) = inline_rect(&page, "rIdPng");
    assert_eq!((w, h), (40.0, 30.0));
    let (left, bottom) = (x, page.size.height - baseline);
    /* Paint order: the float behind the text, then the inline PNG. */
    let block = image_blocks(&content_of(&page)).swap_remove(1);
    assert_corners(
        cm(&block[0]),
        [(left, bottom + h), (left, bottom), (left + w, bottom + h)],
        "inline",
    );
}

/// The `tools/pdf-validate --native` document of framed pictures: an inline
/// PNG lying on its side, a cropped float behind the text and, in front of
/// it, one cropped, mirrored and tilted; both are washed out, the JPEG through
/// a `/Decode` that ends above 1 (issue #1033). The stack, the page, its media
/// and its text.
pub(super) fn framed_pictures_fixture()
-> (FontStack, PageBox, HashMap<String, ImageBlob>, &'static str) {
    let stack = liberation_stack();
    let mut page = image_page(&stack);
    let crop = engine::ImageCrop {
        left: 25_000,
        top: 10_000,
        right: 25_000,
        bottom: -20_000,
    };
    page.floats[0].framing.crop = crop;
    page.floats[0].framing.washout = true;
    page.floats[1].framing = engine::ImageFraming {
        crop,
        rotation: 1_800_000,
        flip_h: true,
        flip_v: false,
        washout: true,
    };
    let LayoutBlock::Paragraph(para) = &mut page.blocks[0] else {
        unreachable!()
    };
    for glyph in para.lines[0]
        .runs
        .iter_mut()
        .flat_map(|r| r.glyphs.iter_mut())
        .filter(|g| g.inline_picture.as_ref().and_then(|p| p.media_key()) == Some("rIdPng"))
    {
        glyph.inline_picture = Some(InlinePicture::new(
            "rIdPng".into(),
            Size {
                width: 30.0,
                height: 40.0,
            },
            engine::ImageFraming {
                rotation: 5_400_000,
                ..Default::default()
            },
        ));
        (glyph.x_offset, glyph.y_offset) = (5.0, -5.0);
    }
    (stack, page, media(), TEXT)
}

/// Tagged, every operator of a framed picture - its matrices, the clip path,
/// the image - sits inside that picture's `Figure` sequence.
#[test]
fn a_framed_picture_stays_inside_its_figure() {
    let (stack, page, media, text) = framed_pictures_fixture();
    let mut out = Vec::new();
    export_pdf_document(
        std::slice::from_ref(&page),
        &stack,
        &[text],
        &media,
        &PdfSemantics::default(),
        PdfExportOptions::new(PdfProfile::Ua1),
        &mut out,
    )
    .expect("export");
    let content = page_content(&objects(&out));
    let mut open: Vec<&str> = Vec::new();
    /* The property dictionary stands on lines of its own between the tag
    and `BDC`. */
    let mut tag = "";
    let mut painted = Vec::new();
    for line in content.lines() {
        if line.starts_with('/') && (line.contains("<<") || line.ends_with("BMC")) {
            tag = line;
        }
        if line.ends_with("BDC") || line.ends_with("BMC") {
            open.push(tag);
        } else if line == "EMC" {
            open.pop().expect("balanced marked content");
        } else if line.ends_with(" cm") || line == "W" || line.ends_with(" Do") {
            let owner = open.last().unwrap_or_else(|| panic!("loose `{line}`"));
            assert!(owner.starts_with("/Figure "), "`{line}` in {owner}");
            painted.push(line.rsplit(' ').next().expect("operator"));
        }
    }
    assert!(open.is_empty());
    /* The crop behind the text, the inline picture on its side, the plain
    JPEG, the cropped + tilted float in front. */
    assert_eq!(
        painted.join(" "),
        "cm W cm Do cm Do cm Do cm W cm Do",
        "{content}"
    );
}
