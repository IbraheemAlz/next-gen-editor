//! Issue #191 — pictures cropped, padded, turned and mirrored inside their
//! frames: the source of `tools/roundtrip`'s `framed_pictures.docx` (step 95,
//! the `picture-framing` visual-diff golden, the e2e
//! `picture-framing.spec.ts`) and of the engine-wasm / PDF framing tests.
//!
//! Every picture is the same 80 x 40 PNG, drawn so that its orientation and
//! crop can be read off any render: the left half is red, the right half blue,
//! a green square marks the top-left corner (12 px = 15 % of the width, 30 % of
//! the height) and a yellow band runs along the bottom (6 px = 15 % of the
//! height). Every frame is 2 in x 1 in.

use super::{A_NS, PIC_NS, R_NS, W_NS, WP_NS, rels, zip_entries};

/// The picture's pixel size.
pub const FLAG_PX: (u32, u32) = (80, 40);
pub const FLAG_RED: [u8; 3] = [208, 32, 32];
pub const FLAG_BLUE: [u8; 3] = [32, 64, 208];
pub const FLAG_GREEN: [u8; 3] = [32, 176, 64];
pub const FLAG_YELLOW: [u8; 3] = [240, 200, 32];

/// Every frame in the document, EMU (2 in x 1 in).
pub const FRAMED_EXTENT: (i64, i64) = (1_828_800, 914_400);

/// The colour of the picture's pixel `(x, y)`.
fn flag_pixel(x: u32, y: u32) -> [u8; 3] {
    if y >= FLAG_PX.1 - 6 {
        FLAG_YELLOW
    } else if x < 12 && y < 12 {
        FLAG_GREEN
    } else if x < FLAG_PX.0 / 2 {
        FLAG_RED
    } else {
        FLAG_BLUE
    }
}

fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = 0xFFFF_FFFF_u32;
    for b in parts.iter().flat_map(|p| p.iter()) {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for v in data {
        a = (a + u32::from(*v)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

/// The picture as an RGB PNG whose image data is one STORED deflate block —
/// built here so the tree needs neither a binary nor an encoder.
pub fn flag_png() -> Vec<u8> {
    let (w, h) = FLAG_PX;
    let mut raw = Vec::with_capacity(((w * 3 + 1) * h) as usize);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend_from_slice(&flag_pixel(x, y));
        }
    }
    let len = raw.len() as u16;
    let mut idat = vec![0x78, 0x01, 0x01];
    idat.extend_from_slice(&len.to_le_bytes());
    idat.extend_from_slice(&(!len).to_le_bytes());
    idat.extend_from_slice(&raw);
    idat.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in [
        (b"IHDR", ihdr.as_slice()),
        (b"IDAT", idat.as_slice()),
        (b"IEND", &[]),
    ] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc32(&[name, data]).to_be_bytes());
    }
    out
}

/// One picture of the document in Word's own markup.
struct Framed {
    id: u32,
    name: &'static str,
    descr: &'static str,
    /// `<a:srcRect>`'s attributes.
    crop: &'static str,
    /// `<a:xfrm>`'s attributes.
    xfrm: &'static str,
    /// `<wp:effectExtent>`: `(l = r, t = b)`.
    effect: (i64, i64),
    float: bool,
}

/// The picture run: `docPr` with alternative text, a hairline outline and an
/// `<a:extLst>` — everything a resize must leave alone.
fn framed_run(p: &Framed) -> String {
    let (cx, cy) = FRAMED_EXTENT;
    let (h, v) = p.effect;
    let (open, wrap, close) = if p.float {
        (
            "<wp:anchor distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" simplePos=\"0\" \
             relativeHeight=\"251658240\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" \
             allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
             <wp:positionH relativeFrom=\"margin\"><wp:align>right</wp:align></wp:positionH>\
             <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>342900</wp:posOffset>\
             </wp:positionV>",
            "<wp:wrapSquare wrapText=\"bothSides\"/>",
            "</wp:anchor>",
        )
    } else {
        (
            "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">",
            "",
            "</wp:inline>",
        )
    };
    let Framed {
        id,
        name,
        descr,
        crop,
        xfrm,
        ..
    } = p;
    format!(
        "<w:r><w:rPr><w:noProof/></w:rPr><w:drawing>{open}\
         <wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
         <wp:effectExtent l=\"{h}\" t=\"{v}\" r=\"{h}\" b=\"{v}\"/>{wrap}\
         <wp:docPr id=\"{id}\" name=\"{name}\" descr=\"{descr}\"/>\
         <wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
         <a:graphic><a:graphicData uri=\"{PIC_NS}\"><pic:pic>\
         <pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"flag.png\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"rId5\"><a:extLst>\
         <a:ext uri=\"{{28A0092B-C50C-407E-A947-70E740481C1C}}\"/></a:extLst></a:blip>\
         <a:srcRect{crop}/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm{xfrm}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>\
         </pic:pic></a:graphicData></a:graphic>{close}</w:drawing></w:r>"
    )
}

/// The document's paragraphs (`U+FFFC` = the picture): whole, cropped, turned,
/// padded, and a floating mirrored + tilted one beside wrapping text.
pub const FRAMED_PICTURE_TEXTS: [&str; 5] = [
    "Whole \u{FFFC} as it is",
    "Cropped \u{FFFC} to its middle",
    "Turned \u{FFFC} on its side",
    "Padded \u{FFFC} all around",
    "\u{FFFC}Text flows around the mirrored picture at the right margin, which is tilted by \
     thirty degrees: the lines beside it end where the corners of the tilted frame begin, \
     and the lines above and below it run across the whole column. The picture covers more \
     of the page than its own two inches by one, because a tilted frame needs a larger box \
     than an upright one, and the text keeps clear of all of it.",
];

/// The `<wp:effectExtent>` of the 30-degree picture: its bounding box is
/// 2 040 987 x 1 706 294 EMU.
const TILTED_EFFECT: (i64, i64) = (106_093, 395_947);

fn framed_pictures() -> [Framed; 5] {
    [
        Framed {
            id: 1,
            name: "Picture 1",
            descr: "The whole flag",
            crop: "",
            xfrm: "",
            effect: (0, 0),
            float: false,
        },
        /* The middle half, without the yellow band: red | blue only. */
        Framed {
            id: 2,
            name: "Picture 2",
            descr: "The middle of the flag",
            crop: " l=\"25000\" r=\"25000\" b=\"15000\"",
            xfrm: "",
            effect: (0, 0),
            float: false,
        },
        Framed {
            id: 3,
            name: "Picture 3",
            descr: "The flag on its side",
            crop: "",
            xfrm: " rot=\"5400000\"",
            /* As Word writes a quarter turn (#868): its box lies on its side,
            and nothing reaches past it. */
            effect: (0, 0),
            float: false,
        },
        Framed {
            id: 4,
            name: "Picture 4",
            descr: "The flag with a margin",
            crop: " l=\"-25000\" t=\"-25000\" r=\"-25000\" b=\"-25000\"",
            xfrm: "",
            effect: (0, 0),
            float: false,
        },
        Framed {
            id: 5,
            name: "Picture 5",
            descr: "The mirrored flag, tilted",
            crop: "",
            xfrm: " rot=\"1800000\" flipH=\"1\"",
            effect: TILTED_EFFECT,
            float: true,
        },
    ]
}

/// `word/document.xml` of [`framed_pictures_docx`].
pub fn framed_pictures_document_xml() -> String {
    let body: String = FRAMED_PICTURE_TEXTS
        .iter()
        .zip(framed_pictures())
        .map(|(text, picture)| {
            let run = |t: &str| {
                if t.is_empty() {
                    String::new()
                } else {
                    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
                }
            };
            let (before, after) = text.split_once('\u{FFFC}').unwrap_or((text, ""));
            format!(
                "<w:p>{}{}{}</w:p>",
                run(before),
                framed_run(&picture),
                run(after)
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"{WP_NS}\" \
         xmlns:a=\"{A_NS}\" xmlns:pic=\"{PIC_NS}\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    )
}

/// The package: one A4 page, five paragraphs, one media part, and a look of
/// its own (15 pt Arial, single lines, no gaps; MIRRORED in `ts/src/harness/
/// stored-zip.ts`), so that text runs above, beside and below the tilted
/// picture whatever a file without styles looks like (issue #932).
pub fn framed_pictures_docx() -> Vec<u8> {
    let document = framed_pictures_document_xml();
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:styles xmlns:w=\"{W_NS}\"><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\"/><w:sz w:val=\"30\"/><w:szCs w:val=\"30\"/>\
         </w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults></w:styles>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[
        ("rId5", super::IMAGE_REL, "media/image1.png"),
        (
            "rId6",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
            "styles.xml",
        ),
    ]);
    let png = flag_png();
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/media/image1.png", png.as_slice()),
    ])
}

/// Issue #1089 — a page with the picture beside its text: at the right margin,
/// with a dashed red border, a shadow and a description.
pub fn bordered_picture_docx() -> Vec<u8> {
    let (cx, cy) = FRAMED_EXTENT;
    let picture = format!(
        "<w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"{WP_NS}\" \
         xmlns:a=\"{A_NS}\" xmlns:pic=\"{PIC_NS}\"><w:body><w:p>\
         <w:r><w:drawing><wp:anchor distT=\"45720\" distB=\"45720\" distL=\"114300\" \
         distR=\"228600\" simplePos=\"0\" relativeHeight=\"251658240\" behindDoc=\"0\" \
         locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"margin\"><wp:align>right</wp:align></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>25400</wp:posOffset>\
         </wp:positionV><wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
         <wp:effectExtent l=\"19050\" t=\"19050\" r=\"19050\" b=\"19050\"/>\
         <wp:wrapSquare wrapText=\"bothSides\"/>\
         <wp:docPr id=\"7\" name=\"Picture 7\" descr=\"A flag\"/><wp:cNvGraphicFramePr/>\
         <a:graphic><a:graphicData uri=\"{PIC_NS}\"><pic:pic>\
         <pic:nvPicPr><pic:cNvPr id=\"7\" name=\"flag.png\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"rId7\"/><a:stretch><a:fillRect/></a:stretch>\
         </pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/>\
         </a:prstGeom><a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"C00000\"/></a:solidFill>\
         <a:prstDash val=\"dash\"/></a:ln><a:effectLst><a:outerShdw blurRad=\"50800\" \
         dist=\"38100\" dir=\"2700000\"><a:srgbClr val=\"000000\"><a:alpha val=\"40000\"/>\
         </a:srgbClr></a:outerShdw></a:effectLst></pic:spPr></pic:pic></a:graphicData>\
         </a:graphic></wp:anchor></w:drawing></w:r><w:r><w:t>beside it</w:t></w:r></w:p>\
         </w:body></w:document>"
    );
    let png = flag_png();
    let image = format!("{R_NS}/image");
    super::docx_of(
        &picture,
        &[("word/media/image1.png", png.as_slice())],
        &[("rId7", image.as_str(), "media/image1.png")],
    )
}

/// The outline of a picture nobody cut to a shape.
pub const PICTURE_RECT: &str = "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>";

/// `<pic:spPr>` of a picture with this `<a:ln>`, as Word writes one.
pub fn border_look(line: &str) -> String {
    format!("{PICTURE_RECT}{line}")
}

/// Issue #869 — the same for a picture cut to the shape `preset`, with what
/// follows its outline.
pub fn shape_look(preset: &str, rest: &str) -> String {
    format!("<a:prstGeom prst=\"{preset}\"><a:avLst/></a:prstGeom>{rest}")
}

/// Issue #1338 — a page with the picture once for each of `looks`, a paragraph
/// each: the attributes of its `<a:xfrm>` and what its `<pic:spPr>` says
/// behind that, in Word's own markup.
pub fn pictures_in_looks_docx(looks: &[(&str, &str)]) -> Vec<u8> {
    let (cx, cy) = FRAMED_EXTENT;
    let pictures: String = looks
        .iter()
        .enumerate()
        .map(|(i, (turn, look))| {
            let id = i + 1;
            format!(
                "<w:p><w:r><w:rPr><w:noProof/></w:rPr><w:drawing>\
                 <wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
                 <wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
                 <wp:effectExtent l=\"76200\" t=\"76200\" r=\"76200\" b=\"76200\"/>\
                 <wp:docPr id=\"{id}\" name=\"Picture {id}\" descr=\"A flag\"/>\
                 <wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/>\
                 </wp:cNvGraphicFramePr>\
                 <a:graphic><a:graphicData uri=\"{PIC_NS}\"><pic:pic>\
                 <pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"flag.png\"/><pic:cNvPicPr/>\
                 </pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rId7\"><a:extLst>\
                 <a:ext uri=\"{{28A0092B-C50C-407E-A947-70E740481C1C}}\"/></a:extLst></a:blip>\
                 <a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
                 <pic:spPr bwMode=\"auto\"><a:xfrm{turn}><a:off x=\"0\" y=\"0\"/>\
                 <a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>{look}</pic:spPr>\
                 </pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
            )
        })
        .collect();
    let document = format!(
        "<w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"{WP_NS}\" \
         xmlns:a=\"{A_NS}\" xmlns:pic=\"{PIC_NS}\"><w:body>{pictures}</w:body></w:document>"
    );
    let png = flag_png();
    let image = format!("{R_NS}/image");
    super::docx_of(
        &document,
        &[("word/media/image1.png", png.as_slice())],
        &[("rId7", image.as_str(), "media/image1.png")],
    )
}

/// Issue #1376 — the same page in VML, as Word 97 to 2003 had it and as Word
/// writes it in compatibility mode: the attributes of each `<v:shape>` and what
/// stands in it behind its `<v:imagedata>`. The first picture brings Word's
/// shape type for a picture along (without a border) when `with_type`.
pub fn vml_pictures_docx(with_type: bool, shapes: &[(&str, &str)]) -> Vec<u8> {
    let pictures: String = shapes
        .iter()
        .enumerate()
        .map(|(i, (says, rest))| {
            let kind = match (i, with_type) {
                (0, true) => crate::parts::page_vml::PICTURE_TYPE,
                _ => "",
            };
            format!(
                "<w:p><w:r><w:pict>{kind}<v:shape id=\"_x0000_i{}\" type=\"#_x0000_t75\" \
                 style=\"width:144pt;height:72pt\" {says}><v:imagedata r:id=\"rId7\" \
                 o:title=\"flag\"/>{rest}</v:shape></w:pict></w:r></w:p>",
                1025 + i
            )
        })
        .collect();
    let document = format!(
        "<w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" \
         xmlns:v=\"urn:schemas-microsoft-com:vml\" \
         xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
         xmlns:w10=\"urn:schemas-microsoft-com:office:word\">\
         <w:body>{pictures}</w:body></w:document>"
    );
    let png = flag_png();
    let image = format!("{R_NS}/image");
    super::docx_of(
        &document,
        &[("word/media/image1.png", png.as_slice())],
        &[("rId7", image.as_str(), "media/image1.png")],
    )
}
