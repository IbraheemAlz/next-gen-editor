//! Issue #934 — a picture watermark set here: the shape Word writes for one, in
//! every header, with one copy of the picture; read again it is the same.

use crate::reader::read_docx;
use crate::test_fixtures::{docx_with_body, page_marks_docx};
use crate::writer::save_docx;
use engine::watermark::{PictureWatermark, Watermark, WatermarkRef, watermark_anchor};
use engine::{DocumentTree, ImageBlob, ImageFraming, InlineKind, InlineObject};

const PT: i64 = engine::EMU_PER_PT;

fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut entry = zip.by_name(name).expect(name);
    let mut out = String::new();
    std::io::Read::read_to_string(&mut entry, &mut out).expect("utf-8");
    out
}

fn names(docx: &[u8]) -> Vec<String> {
    let zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut names: Vec<String> = zip.file_names().map(str::to_string).collect();
    names.sort();
    names
}

fn open(docx: &[u8]) -> DocumentTree {
    read_docx(docx).expect("read").document
}

fn saved(doc: &DocumentTree) -> Vec<u8> {
    save_docx(doc).expect("save")
}

/// A picture of 200 x 100 pt.
fn seal(scale: Option<f64>, washout: bool) -> PictureWatermark {
    PictureWatermark {
        picture: ImageBlob {
            content_type: "image/png".into(),
            data: b"a seal".to_vec().into(),
        },
        size: (200 * PT, 100 * PT),
        scale,
        washout,
    }
}

fn with(doc: &DocumentTree, mark: &PictureWatermark) -> DocumentTree {
    doc.try_set_picture_watermark(mark).expect("a change")
}

fn shown(doc: &DocumentTree) -> &InlineObject {
    match doc.shown_watermark() {
        Some(WatermarkRef::Picture(o)) => o,
        other => panic!("{other:?}"),
    }
}

/// The frame of a picture in points, and its framing.
fn look(o: &InlineObject) -> ((f64, f64), ImageFraming) {
    let InlineKind::Image {
        width_emu,
        height_emu,
        framing,
        ..
    } = &o.kind
    else {
        panic!("{:?}", o.kind);
    };
    let pt = |emu: i64| emu as f64 / PT as f64;
    ((pt(*width_emu), pt(*height_emu)), *framing)
}

#[test]
fn a_new_picture_watermark_is_the_shape_word_writes() {
    let docx = page_marks_docx();
    let doc = open(&docx);
    let mark = seal(None, true);
    let next = with(&doc, &mark);
    assert!(next.try_set_picture_watermark(&mark).is_none(), "there");
    let out = saved(&next);

    /* One part, whatever the number of headers, and a header for the first
    page of the first section, which had none. */
    let media: Vec<_> = names(&out)
        .into_iter()
        .filter(|n| n.contains("/media/"))
        .collect();
    assert_eq!(media, ["word/media/image1.png"]);
    let headers: Vec<_> = names(&out)
        .into_iter()
        .filter(|n| n.starts_with("word/header"))
        .collect();
    assert_eq!(headers.len(), 4, "{headers:?}");
    let mut ids = std::collections::BTreeSet::new();
    for name in &headers {
        let xml = part(&out, name);
        assert_eq!(xml.matches("<v:shape ").count(), 1, "{xml}");
        assert!(!xml.contains("PowerPlusWaterMarkObject"), "{xml}");
        let id = xml.split("<v:shape id=\"").nth(1).expect("a shape");
        let id = id.split('"').next().expect("an id");
        assert!(id.starts_with("WordPictureWatermark"), "{id}");
        ids.insert(id.to_string());
        assert!(xml.contains(" gain=\"19661f\" blacklevel=\"22938f\"/>"));
        assert!(xml.contains("xmlns:r="), "{xml}");
        let rels = part(
            &out,
            &name
                .replace("word/", "word/_rels/")
                .replace(".xml", ".xml.rels"),
        );
        let rid = xml.split("<v:imagedata r:id=\"").nth(1).expect("a picture");
        let rid = rid.split('"').next().expect("an id");
        assert!(rels.contains(&format!("Id=\"{rid}\"")), "{rid} {rels}");
        assert!(rels.contains("Target=\"media/image1.png\""), "{rels}");
    }
    assert_eq!(ids.len(), 4, "shape ids are apart");

    let back = open(&out);
    let (o, new) = (shown(&back), shown(&next));
    assert_eq!(look(o), look(new));
    assert!(look(o).1.washout);
    assert_eq!(o.anchor.as_deref(), Some(&watermark_anchor()));
    let refs = engine::resolve_hf_inheritance(&back.effective_sections());
    for (rid, text) in [
        (&refs[1].0.default, "The default header"),
        (&refs[1].0.even, "The even header"),
        (&refs[1].0.first, "The first header"),
    ] {
        let blocks = &back.headers[rid.as_deref().expect("header")];
        let p = blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(p.text, format!("\u{FFFC}{text}"));
    }

    /* A text takes its place, and the picture leaves the file. */
    let text = Watermark {
        text: "DRAFT".into(),
        ..Watermark::default()
    };
    let out = saved(&next.try_set_watermark(Some(&text)).expect("a change"));
    assert!(names(&out).iter().all(|n| !n.contains("/media/")));
    let gone = next.try_set_watermark(None).expect("a change");
    assert_eq!(gone.shown_watermark(), None);
}

#[test]
fn it_fills_the_margins_or_has_the_size_it_is_given() {
    /* A4 with 1 in margins: 451.3 x 697.9 pt. */
    let doc = open(&docx_with_body(
        "<w:p/><w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
<w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\"/></w:sectPr>",
    ));
    let size = |mark: &PictureWatermark| look(shown(&open(&saved(&with(&doc, mark))))).0;
    assert_eq!(size(&seal(None, false)), (451.3, 225.65));
    let mut high = seal(None, false);
    high.size = (100 * PT, 1_000 * PT);
    assert_eq!(size(&high), (69.79, 697.9));
    assert_eq!(size(&seal(Some(1.0), false)), (200.0, 100.0));
    assert_eq!(size(&seal(Some(0.5), false)), (100.0, 50.0));
    /* Never past what a drawing can measure. */
    assert_eq!(size(&seal(Some(1.0e9), false)), (1584.0, 792.0));
    let mut nothing = seal(None, false);
    nothing.size = (0, 0);
    let (w, h) = size(&nothing);
    assert!(w > 0.0 && h > 0.0);

    let plain = with(&doc, &seal(None, false));
    assert!(!look(shown(&plain)).1.washout);
    let out = saved(&plain);
    assert!(!part(&out, "word/header1.xml").contains("blacklevel"));
    /* Pale instead: a change of its own. */
    assert!(look(shown(&with(&plain, &seal(None, true)))).1.washout);
}

/// What Word's own shape does not say is written as a drawing, and that is
/// still the watermark when the file is opened again.
#[test]
fn a_described_picture_watermark_keeps_its_name() {
    let doc = open(&docx_with_body("<w:p/>"));
    let mut next = with(&doc, &seal(Some(1.0), true));
    for blocks in next.headers.values_mut() {
        for b in blocks {
            let engine::Block::Paragraph(p) = b else {
                continue;
            };
            for o in &mut p.inline_objects {
                assert!(o.set_alt_text("The seal of the office", false));
            }
        }
    }
    let out = saved(&next);
    let xml = part(&out, "word/header1.xml");
    assert!(
        xml.contains("<wp:anchor") && !xml.contains("<v:shape"),
        "{xml}"
    );
    let back = open(&out);
    assert!(look(shown(&back)).1.washout);
    let alt = shown(&back).alt_text().expect("a description");
    assert_eq!(alt.text, "The seal of the office");
}
