//! Issue #191 — a picture's crop, rotation and flips through the `.docx`
//! reader and writer: read into the model, byte-identical on a zero-edit
//! save, untouched by a resize or a drag (which change only their own
//! numbers in the source markup), and spelled out when a picture has to be
//! regenerated from the typed fields.

use crate::reader::read_docx;
use crate::test_fixtures::{
    FRAMED_EXTENT, docx_with_body, framed_pictures_document_xml, framed_pictures_docx,
};
use crate::writer::{save_docx, write_docx};
use engine::{
    Block, DocumentTree, FloatOffset, ImageCrop, ImageFraming, InlineKind, InlineObject, Paragraph,
};

const QUARTER: i32 = 90 * 60_000;

fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut entry = zip.by_name(name).expect("part");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut entry, &mut out).expect("utf-8");
    out
}

fn document_xml(docx: &[u8]) -> String {
    part(docx, "word/document.xml")
}

fn picture(doc: &DocumentTree, block: usize) -> InlineObject {
    doc.blocks[block]
        .as_paragraph()
        .expect("paragraph")
        .inline_objects[0]
        .clone()
}

fn image_of(o: &InlineObject) -> ((i64, i64), ImageFraming) {
    match &o.kind {
        InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } => ((*width_emu, *height_emu), *framing),
        other => panic!("a picture, got {other:?}"),
    }
}

fn crop(left: i32, top: i32, right: i32, bottom: i32) -> ImageCrop {
    ImageCrop {
        left,
        top,
        right,
        bottom,
    }
}

/// The five framings of the fixture.
fn expected() -> [ImageFraming; 5] {
    let base = ImageFraming::default();
    [
        base,
        ImageFraming {
            crop: crop(25_000, 0, 25_000, 15_000),
            ..base
        },
        ImageFraming {
            rotation: QUARTER,
            ..base
        },
        ImageFraming {
            crop: crop(-25_000, -25_000, -25_000, -25_000),
            ..base
        },
        ImageFraming {
            rotation: 30 * 60_000,
            flip_h: true,
            ..base
        },
    ]
}

#[test]
fn the_reader_models_crop_rotation_and_flips() {
    let doc = read_docx(&framed_pictures_docx()).expect("read");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let doc = doc.document;
    for (i, want) in expected().into_iter().enumerate() {
        let (extent, framing) = image_of(&picture(&doc, i));
        assert_eq!(framing, want, "picture {i}");
        assert_eq!(extent, FRAMED_EXTENT, "picture {i}: the unrotated frame");
    }
    assert!(picture(&doc, 4).is_floating());
    assert_eq!(engine::first_image_beyond_bound(&doc), None);
}

#[test]
fn a_zero_edit_save_is_byte_identical() {
    let parsed = read_docx(&framed_pictures_docx()).expect("read");
    let saved = write_docx(&parsed, &parsed.document).expect("write");
    assert_eq!(document_xml(&saved), framed_pictures_document_xml());
    /* The live editor's path (no archive, the tree alone). */
    let saved = save_docx(&parsed.document).expect("save");
    assert_eq!(document_xml(&saved), framed_pictures_document_xml());
}

/// The paragraph XML of block `i` in `xml`.
fn paragraphs(xml: &str) -> Vec<&str> {
    xml.split("<w:p>").skip(1).collect()
}

/// A resize of each picture in turn: its own extents and — of a turned one —
/// the bounding box's share of `effectExtent` change, nothing else does in the
/// whole part; the picture reads back at the new size with its crop, rotation
/// and flips.
#[test]
fn a_resize_keeps_crop_rotation_and_every_other_byte() {
    let parsed = read_docx(&framed_pictures_docx()).expect("read");
    let source = framed_pictures_document_xml();
    let (cx, cy) = FRAMED_EXTENT;
    let (nw, nh) = (cx / 2, cy / 2);
    for (i, want) in expected().into_iter().enumerate() {
        let at = picture(&parsed.document, i).at;
        let resized =
            parsed
                .document
                .resize_inline_image_at(&engine::BlockPath::top(i as u32), at, nw, nh);
        let saved = save_docx(&resized).expect("save");
        let xml = document_xml(&saved);
        let (h, v) = want.effect_extent_emu(cx, cy);
        let (half_h, half_v) = want.effect_extent_emu(nw, nh);
        let before = paragraphs(&source);
        let mut after: Vec<String> = before.iter().map(|p| p.to_string()).collect();
        after[i] = after[i]
            .replace(
                &format!("cx=\"{cx}\" cy=\"{cy}\""),
                &format!("cx=\"{nw}\" cy=\"{nh}\""),
            )
            .replace(
                &format!("l=\"{h}\" t=\"{v}\" r=\"{h}\" b=\"{v}\""),
                &format!("l=\"{half_h}\" t=\"{half_v}\" r=\"{half_h}\" b=\"{half_v}\""),
            );
        assert_eq!(paragraphs(&xml), after, "picture {i}");
        let back = read_docx(&saved).expect("reread").document;
        assert_eq!(
            image_of(&picture(&back, i)),
            ((nw, nh), want),
            "picture {i}"
        );
    }
}

/// A drag of the floating, mirrored, tilted picture re-writes its two
/// positions only.
#[test]
fn a_drag_keeps_crop_rotation_and_every_other_byte() {
    let parsed = read_docx(&framed_pictures_docx()).expect("read");
    let moved =
        parsed
            .document
            .move_floating_image_at(&engine::BlockPath::top(4), 0, 914_400, -63_500);
    let saved = save_docx(&moved).expect("save");
    let want = framed_pictures_document_xml()
        .replace(
            "<wp:align>right</wp:align>",
            "<wp:posOffset>914400</wp:posOffset>",
        )
        .replace(
            "<wp:posOffset>342900</wp:posOffset>",
            "<wp:posOffset>-63500</wp:posOffset>",
        );
    assert_eq!(document_xml(&saved), want);
    let back = picture(&read_docx(&saved).expect("reread").document, 4);
    assert_eq!(image_of(&back), (FRAMED_EXTENT, expected()[4]));
    assert_eq!(
        back.anchor.expect("floating").position_h.offset,
        FloatOffset::Emu(914_400)
    );
}

/// A picture with no source markup (pasted, or its element could not be kept)
/// is written from the typed fields: crop, rotation, flips and the
/// `effectExtent` its bounding box needs, in schema order.
#[test]
fn a_regenerated_picture_spells_its_framing() {
    let parsed = read_docx(&framed_pictures_docx()).expect("read");
    let mut doc = parsed.document.clone();
    for b in doc.blocks.iter_mut() {
        if let Block::Paragraph(p) = b {
            for io in &mut p.inline_objects {
                io.source_xml = None;
            }
            (p.dirty, p.source_xml) = (true, None);
        }
    }
    let saved = write_docx(&parsed, &doc).expect("write");
    crate::check_document_xml_well_formed(&saved).expect("well-formed");
    let xml = document_xml(&saved);
    for want in [
        "<a:blip r:embed=\"rId5\"/><a:srcRect l=\"25000\" r=\"25000\" b=\"15000\"/><a:stretch>",
        "<a:srcRect l=\"-25000\" t=\"-25000\" r=\"-25000\" b=\"-25000\"/>",
        "<a:xfrm rot=\"5400000\"><a:off",
        "<a:xfrm rot=\"1800000\" flipH=\"1\"><a:off",
        "<wp:effectExtent l=\"106093\" t=\"395947\" r=\"106093\" b=\"395947\"/>",
    ] {
        assert_eq!(xml.matches(want).count(), 1, "{want}: {xml}");
    }
    assert_eq!(
        xml.matches("<a:srcRect").count(),
        2,
        "a whole picture has none"
    );
    let none = "<wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>";
    assert_eq!(
        xml.matches(none).count(),
        4,
        "nor does a quarter turn: {xml}"
    );
    let back = read_docx(&saved).expect("reread").document;
    for (i, want) in expected().into_iter().enumerate() {
        assert_eq!(
            image_of(&picture(&back, i)),
            (FRAMED_EXTENT, want),
            "picture {i}"
        );
    }
}

/// The same pictures inside a table cell: the same parser, the same writer.
#[test]
fn a_cell_picture_is_framed_and_resized_like_a_body_one() {
    let body = framed_pictures_document_xml();
    let cropped = paragraphs(&body)[1].split("</w:p>").next().expect("one");
    let xml = body.replacen(
        &format!("<w:p>{cropped}</w:p>"),
        &format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
             <w:tblGrid><w:gridCol w:w=\"6000\"/></w:tblGrid><w:tr><w:tc>\
             <w:tcPr><w:tcW w:w=\"6000\" w:type=\"dxa\"/></w:tcPr><w:p>{cropped}</w:p>\
             </w:tc></w:tr></w:tbl>"
        ),
        1,
    );
    let docx = with_document_xml(&framed_pictures_docx(), &xml);
    let parsed = read_docx(&docx).expect("read");
    let path = engine::BlockPath {
        steps: vec![
            engine::PathStep::Block(1),
            engine::PathStep::Cell { row: 0, col: 0 },
            engine::PathStep::Block(0),
        ],
    };
    let cell_picture = |doc: &DocumentTree| -> InlineObject {
        doc.paragraph_at_path(&path).expect("cell").inline_objects[0].clone()
    };
    let before = cell_picture(&parsed.document);
    assert_eq!(image_of(&before), (FRAMED_EXTENT, expected()[1]));
    let resized = parsed
        .document
        .resize_inline_image_at(&path, before.at, 914_400, 457_200);
    let saved = save_docx(&resized).expect("save");
    let out = document_xml(&saved);
    let (cx, cy) = FRAMED_EXTENT;
    let changed = cropped.replace(
        &format!("cx=\"{cx}\" cy=\"{cy}\""),
        "cx=\"914400\" cy=\"457200\"",
    );
    assert_eq!(out, xml.replacen(cropped, &changed, 1));
}

/// A VML picture (`w:pict`) carries its crop, rotation and mirror in its own
/// spelling, which a resize leaves alone (issue #941).
#[test]
fn a_resized_vml_picture_keeps_its_framing() {
    let pict = "<w:pict><v:shape id=\"s1\" style=\"width:144pt;height:72pt;rotation:90;flip:x\">\
                <v:imagedata r:id=\"rId5\" cropleft=\"16384f\" cropright=\".25\"/></v:shape></w:pict>";
    let source = framed_pictures_document_xml();
    let first = paragraphs(&source)[0].split("</w:p>").next().expect("one");
    let xml = source
        .replacen(first, &format!("<w:r>{pict}</w:r>"), 1)
        .replacen(
            "<w:document ",
            "<w:document xmlns:v=\"urn:schemas-microsoft-com:vml\" ",
            1,
        );
    let docx = with_document_xml(&framed_pictures_docx(), &xml);
    let parsed = read_docx(&docx).expect("read");
    let want = ImageFraming {
        crop: crop(25_000, 0, 25_000, 0),
        rotation: QUARTER,
        flip_h: true,
        flip_v: false,
        washout: false,
    };
    assert_eq!(
        image_of(&picture(&parsed.document, 0)),
        (FRAMED_EXTENT, want)
    );
    assert_eq!(
        document_xml(&save_docx(&parsed.document).expect("save")),
        xml,
        "zero edit"
    );
    let resized =
        parsed
            .document
            .resize_inline_image_at(&engine::BlockPath::top(0), 0, 914_400, 457_200);
    let saved = save_docx(&resized).expect("save");
    crate::check_document_xml_well_formed(&saved).expect("well-formed");
    let back = read_docx(&saved).expect("reread").document;
    assert_eq!(image_of(&picture(&back, 0)), ((914_400, 457_200), want));
    assert_eq!(
        document_xml(&saved),
        xml.replace("width:144pt;height:72pt", "width:72pt;height:36pt")
    );
}

/// `docx` with its main part replaced.
fn with_document_xml(docx: &[u8], xml: &str) -> Vec<u8> {
    use std::io::Write;
    let mut src = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut out = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut out));
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..src.len() {
            let mut e = src.by_index(i).expect("entry");
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut e, &mut data).expect("read");
            zip.start_file(e.name().to_string(), opts).expect("entry");
            if e.name() == "word/document.xml" {
                data = xml.as_bytes().to_vec();
            }
            zip.write_all(&data).expect("write");
        }
        zip.finish().expect("finish");
    }
    out
}

/// Hostile values in a whole document: the read succeeds, every value is in
/// its bound, the source bytes stay.
#[test]
fn hostile_framings_are_read_within_bounds_and_kept_verbatim() {
    let xml = framed_pictures_document_xml()
        .replace(
            "l=\"25000\" r=\"25000\" b=\"15000\"",
            "l=\"1e30\" r=\"NaN\" b=\"-1e30\"",
        )
        .replace("rot=\"5400000\"", "rot=\"-2147483648\"")
        .replace("rot=\"1800000\"", "rot=\"inf\"");
    let docx = with_document_xml(&framed_pictures_docx(), &xml);
    let parsed = read_docx(&docx).expect("read");
    assert_eq!(parsed.warnings.len(), 4, "{:?}", parsed.warnings);
    assert_eq!(engine::first_image_beyond_bound(&parsed.document), None);
    let (_, cropped) = image_of(&picture(&parsed.document, 1));
    assert_eq!(cropped.crop, crop(engine::MAX_CROP, 0, 0, engine::MIN_CROP));
    assert_eq!(cropped.crop.window(), None, "nothing is left to paint");
    let saved = save_docx(&parsed.document).expect("save");
    assert_eq!(document_xml(&saved), xml);
}

/// An engine-made document with a framed picture and no package round-trips
/// through the minimal writer.
#[test]
fn a_package_less_document_keeps_its_framing() {
    let want = ImageFraming {
        crop: crop(10_000, 0, 0, 5_000),
        rotation: 180 * 60_000,
        flip_h: false,
        flip_v: true,
        washout: false,
    };
    let mut p = Paragraph {
        text: "\u{FFFC}".into(),
        ..Default::default()
    };
    p.inline_objects.push(InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: "nge_img_1".into(),
            width_emu: 914_400,
            height_emu: 457_200,
            media_key: None,
            framing: want,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    let mut doc = DocumentTree::from_blocks([Block::Paragraph(p)]);
    doc.media.insert(
        "nge_img_1".into(),
        engine::ImageBlob {
            content_type: "image/png".into(),
            data: crate::test_fixtures::flag_png().into(),
        },
    );
    let saved = save_docx(&doc).expect("save");
    let back = read_docx(&saved).expect("reread").document;
    assert_eq!(image_of(&picture(&back, 0)), ((914_400, 457_200), want));
    /* And a picture-less document mentions neither. */
    let plain = save_docx(&read_docx(&docx_with_body("<w:p/>")).expect("read").document);
    assert!(!document_xml(&plain.expect("save")).contains("srcRect"));
}
