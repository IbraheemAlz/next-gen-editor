//! Issues #1338 / #869 / #942 — what the `<pic:spPr>` of a picture says about
//! its look, and that a changed wrap keeps all of it.

use crate::opc::archive::DocxArchive;
use crate::test_fixtures::{
    border_look, bordered_picture_docx, pictures_in_looks_docx, shape_look, vml_pictures_docx,
};
use crate::{read_docx, write_docx};
use engine::drawing::{
    LineStripes, Shape, ShapeFill, ShapeGeometry, ShapeLine, ShapeLineJoin, ShapeShadow,
};
use engine::{BlockPath, PictureWrap, WrapKind};

fn read(looks: &[&str]) -> DocxArchive {
    let looks: Vec<(&str, &str)> = looks.iter().map(|l| ("", *l)).collect();
    read_docx(&pictures_in_looks_docx(&looks)).expect("read")
}

/// The look of every picture, one a paragraph.
fn looks(archive: &DocxArchive) -> Vec<Option<Shape>> {
    let paragraphs = archive
        .document
        .blocks
        .iter()
        .filter_map(|b| b.as_paragraph());
    paragraphs
        .flat_map(|p| &p.inline_objects)
        .map(|o| {
            assert!(o.drawing.is_none(), "it is a picture");
            o.look.as_deref().cloned()
        })
        .collect()
}

fn line(look: &Option<Shape>) -> ShapeLine {
    look.clone().and_then(|l| l.line).expect("a border")
}

fn body(docx: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    let mut xml = String::new();
    let mut entry = zip.by_name("word/document.xml").unwrap();
    std::io::Read::read_to_string(&mut entry, &mut xml).unwrap();
    xml
}

#[test]
fn a_border_is_read_like_the_line_of_a_shape() {
    let borders = [
        r#"<a:ln w="76200" cap="sq" cmpd="thickThin"><a:solidFill><a:srgbClr val="C00000"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:effectLst/>"#,
        r#"<a:ln w="12700"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:prstDash val="dash"/></a:ln>"#,
        r#"<a:ln><a:solidFill><a:schemeClr val="accent1"><a:alpha val="50000"/></a:schemeClr></a:solidFill></a:ln>"#,
    ]
    .map(border_look);
    let archive = read(&borders.each_ref().map(String::as_str));
    let looks = looks(&archive);
    let first = line(&looks[0]);
    assert_eq!(
        (first.width_emu, &first.paint, first.join, first.stripes),
        (
            76_200,
            &ShapeFill::Solid([0xC0, 0, 0, 255]),
            ShapeLineJoin::Miter,
            LineStripes::ThickThin
        )
    );
    assert!(first.dash.is_empty());
    let theme = line(&looks[1]);
    assert_eq!(theme.paint, ShapeFill::Solid([0, 0, 0, 255]));
    assert_eq!(
        (theme.width_emu, &theme.dash[..]),
        (12_700, &[4_000, 3_000][..])
    );
    let accent = line(&looks[2]);
    assert_eq!(accent.width_emu, 9_525, "a line that names no width");
    assert_eq!(accent.paint, ShapeFill::Solid([0x44, 0x72, 0xC4, 128]));
}

#[test]
fn a_picture_without_a_border_has_no_look() {
    let plain = [
        /* What Word writes for a picture that was pasted. */
        "<a:noFill/><a:ln><a:noFill/></a:ln>",
        "<a:ln w=\"9525\"/>",
        "",
    ]
    .map(border_look);
    let archive = read(&plain.each_ref().map(String::as_str));
    assert_eq!(looks(&archive), [None, None, None]);
}

#[test]
fn a_save_without_an_edit_keeps_every_byte() {
    let look = border_look(
        r#"<a:ln w="28575" cmpd="dbl"><a:solidFill><a:srgbClr val="C00000"/></a:solidFill></a:ln>"#,
    );
    let source = pictures_in_looks_docx(&[(" rot=\"1800000\"", look.as_str())]);
    let archive = read_docx(&source).unwrap();
    assert!(looks(&archive)[0].is_some());
    assert_eq!(
        body(&write_docx(&archive, &archive.document).unwrap()),
        body(&source)
    );
}

#[test]
fn a_picture_cut_to_a_shape_names_it() {
    let shape = r#"<a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="val 30000"/></a:avLst></a:prstGeom>"#;
    let archive = read(&[shape, &shape_look("ellipse", "")]);
    let geometry: Vec<ShapeGeometry> = looks(&archive)
        .into_iter()
        .map(|look| look.expect("a look").geometry)
        .collect();
    let round = ShapeGeometry::Preset {
        name: "roundRect".into(),
        adjust: vec![("adj".into(), 30_000)],
    };
    assert_eq!(geometry, [round, ShapeGeometry::preset("ellipse")]);
}

/// Issue #869 — a picture that fills a shape, here what lies behind another
/// one, covers the rectangle it names.
#[test]
fn a_picture_fill_covers_its_rectangle() {
    let look = border_look(
        r#"<a:blipFill><a:blip r:embed="rId7"/><a:stretch><a:fillRect l="25000" r="25000"/></a:stretch></a:blipFill><a:ln><a:noFill/></a:ln>"#,
    );
    let fill = looks(&read(&[&look]))[0].clone().expect("a look").fill;
    let ShapeFill::Picture { crop, .. } = fill else {
        panic!("{fill:?}")
    };
    assert_eq!((crop.left, crop.right), (-50_000, -50_000));
}

/// Issue #1376 — a picture in VML has the border its shape says: the stroke,
/// which Word's shape type for a picture switches off, or the borders of its
/// four sides. The model has one line, so a border under it only is none.
#[test]
fn a_picture_in_vml_has_the_border_of_its_shape() {
    let sides = |of: &[&str]| -> String {
        let side = |s: &&str| format!("<w10:border{s} type=\"double\" width=\"8\"/>");
        of.iter().map(side).collect()
    };
    let around = sides(&["top", "left", "bottom", "right"]);
    let source = vml_pictures_docx(
        true,
        &[
            (
                r##"stroked="t" strokecolor="#c00000" strokeweight="3pt""##,
                r#"<v:stroke dashstyle="dash"/>"#,
            ),
            ("", ""),
            (r##"stroked="f" strokecolor="#c00000""##, ""),
            (r##"o:bordertopcolor="#00c000""##, &around),
            ("", &sides(&["bottom"])),
        ],
    );
    let archive = read_docx(&source).unwrap();
    let looks = looks(&archive);
    let stroked = line(&looks[0]);
    assert_eq!(
        (stroked.width_emu, &stroked.paint, stroked.join),
        (
            38_100,
            &ShapeFill::Solid([0xC0, 0, 0, 255]),
            ShapeLineJoin::Miter
        )
    );
    assert_eq!(stroked.dash[..], [4_000, 3_000]);
    let four = line(&looks[3]);
    assert_eq!(
        (four.width_emu, four.paint, four.stripes),
        (
            38_100,
            ShapeFill::Solid([0, 0xC0, 0, 255]),
            LineStripes::Double
        )
    );
    assert_eq!([&looks[1], &looks[2], &looks[4]], [&None, &None, &None]);
    assert_eq!(
        body(&write_docx(&archive, &archive.document).unwrap()),
        body(&source)
    );
}

/// A picture whose shape type the document does not define has no border, but
/// for one that says so itself.
#[test]
fn a_picture_in_vml_without_its_type_has_no_border() {
    let source = vml_pictures_docx(false, &[("", ""), ("stroked=\"t\"", "")]);
    let looks = looks(&read_docx(&source).unwrap());
    assert_eq!(looks[0], None);
    let line = line(&looks[1]);
    assert_eq!(
        (line.width_emu, line.paint),
        (9_525, ShapeFill::Solid([0, 0, 0, 255]))
    );
}

/// Issue #869 — a new wrap changes the wrap and the layer. The outline, the
/// effects, the shape and the name are the file's.
#[test]
fn a_new_wrap_keeps_the_look_of_a_picture() {
    let source = bordered_picture_docx();
    let archive = read_docx(&source).unwrap();
    let was = body(&source);
    for (wrap, behind_doc, element) in [
        (WrapKind::TopAndBottom, false, "<wp:wrapTopAndBottom/>"),
        (WrapKind::None, false, "<wp:wrapNone/>"),
        (WrapKind::None, true, "<wp:wrapNone/>"),
    ] {
        let wrap = PictureWrap::Floating { wrap, behind_doc };
        let path = BlockPath::top(0);
        let doc = &archive.document;
        let edited = doc.try_set_picture_wrap_at(&path, 0, wrap, (0, 0));
        let saved = write_docx(&archive, &edited.expect("another wrap")).unwrap();
        let mut want = was.replace("<wp:wrapSquare wrapText=\"bothSides\"/>", element);
        if behind_doc {
            want = want.replace("behindDoc=\"0\"", "behindDoc=\"1\"");
        }
        assert_eq!(body(&saved), want);
        assert_eq!(looks(&read_docx(&saved).unwrap()), looks(&archive));
    }
}

/// Issue #869 — a picture whose drawing cannot be spliced (inside an
/// `mc:AlternateContent`) is made anew: with its look.
#[test]
fn a_picture_made_anew_keeps_its_look() {
    let source = bordered_picture_docx();
    let archive = read_docx(&source).unwrap();
    let mut doc = archive.document.clone();
    let block = doc.blocks.get_mut(0).unwrap();
    let paragraph = block.as_paragraph_mut().unwrap();
    paragraph.dirty = true;
    paragraph.inline_objects[0].source_xml = None;
    let saved = write_docx(&archive, &doc).unwrap();
    assert!(!body(&saved).contains("name=\"flag.png\""), "made anew");
    assert_eq!(looks(&read_docx(&saved).unwrap()), looks(&archive));
}

/// Issue #942 — Word's "Offset: Bottom Right" and "Perspective: Upper Left".
#[test]
fn a_shadow_is_read() {
    let black =
        r#"<a:prstClr val="black"><a:alpha val="40000"/></a:prstClr></a:outerShdw></a:effectLst>"#;
    let looks = [
        r#"<a:effectLst><a:outerShdw blurRad="50800" dist="38100" dir="2700000" algn="tl" rotWithShape="0">"#,
        r#"<a:effectLst><a:outerShdw blurRad="76200" dir="13500000" sy="23000" kx="1200000" algn="br">"#,
    ]
    .map(|shadow| border_look(&format!("<a:ln><a:noFill/></a:ln>{shadow}{black}")));
    let archive = read(&looks.each_ref().map(String::as_str));
    let shadows: Vec<ShapeShadow> = self::looks(&archive)
        .into_iter()
        .map(|look| *look.and_then(|l| l.shadow).expect("a shadow"))
        .collect();
    let offset = ShapeShadow {
        color: [0, 0, 0, 102],
        blur_emu: 50_800,
        distance_emu: 38_100,
        direction: 2_700_000,
        scale: [100_000, 100_000],
        skew: [0, 0],
        align: [0, 0],
        turns: false,
    };
    let leaning = ShapeShadow {
        blur_emu: 76_200,
        distance_emu: 0,
        direction: 13_500_000,
        scale: [100_000, 23_000],
        skew: [1_200_000, 0],
        align: [100_000, 100_000],
        turns: true,
        ..offset
    };
    assert_eq!(shadows, [offset, leaning]);
    /* Effects that are no outer shadow are not shown yet. */
    let glow =
        r#"<a:effectLst><a:glow rad="63500"><a:srgbClr val="FF0000"/></a:glow></a:effectLst>"#;
    assert_eq!(self::looks(&read(&[&border_look(glow)])), [None]);
}
