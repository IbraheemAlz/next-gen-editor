//! Issue #894 — pictures with a link of their own, as Word writes it into the
//! drawing: `<a:hlinkClick r:id>` in the `<wp:docPr>` and again in the
//! `<pic:cNvPr>`, no `<w:hyperlink>` around the run.

use super::{A_NS, HEADER_REL, IMAGE_REL, PIC_NS, R_NS, W_NS, WP_NS, flag_png, zip_entries};

/// Where the pictures of [`linked_pictures_docx`] lead: the one in the line,
/// the floating one, the one to a place in the document, the one in a table,
/// the one in the header.
pub const PICTURE_LINKS: [&str; 5] = [
    "https://line.example/?a=1&b=2",
    "https://float.example/",
    "#Place",
    "https://cell.example/",
    "https://header.example/",
];

/// The run of a picture, 1 x 1/2 in, whose link is the relationship `row`
/// (none when empty). `float` puts it at the right margin.
pub fn linked_picture_run(row: &str, float: bool) -> String {
    let click = |tip: &str| match row {
        "" => String::new(),
        row => format!("<a:hlinkClick r:id=\"{row}\"{tip}/>"),
    };
    let (open, wrap, close) = if float {
        (
            "<wp:anchor distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" simplePos=\"0\" \
             relativeHeight=\"251658240\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" \
             allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
             <wp:positionH relativeFrom=\"margin\"><wp:align>right</wp:align></wp:positionH>\
             <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset>\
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
    format!(
        "<w:r><w:rPr><w:noProof/></w:rPr><w:drawing>{open}\
         <wp:extent cx=\"914400\" cy=\"457200\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>\
         {wrap}<wp:docPr id=\"1\" name=\"Picture 1\" descr=\"A flag\">{}</wp:docPr>\
         <wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri=\"{PIC_NS}\"><pic:pic>\
         <pic:nvPicPr><pic:cNvPr id=\"1\" name=\"flag.png\">{}</pic:cNvPr><pic:cNvPicPr/>\
         </pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rId5\"/><a:stretch><a:fillRect/>\
         </a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"914400\" cy=\"457200\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/>\
         </a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>{close}</w:drawing></w:r>",
        click(" tooltip=\"Tips &amp; tricks\""),
        click(""),
    )
}

/// `before`, a picture, `after` in one paragraph.
fn paragraph(before: &str, run: &str, after: &str) -> String {
    let text = |t: &str| match t {
        "" => String::new(),
        t => format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>"),
    };
    format!("<w:p>{}{run}{}</w:p>", text(before), text(after))
}

/// A page with a picture for each of [`PICTURE_LINKS`]: in the line, floating
/// beside text, to the bookmark `Place`, in a table cell; the last one in the
/// header, whose part has relationships of its own under the same ids.
pub fn linked_pictures_docx() -> Vec<u8> {
    let body = [
        paragraph("In line ", &linked_picture_run("rId10", false), " here"),
        paragraph("", &linked_picture_run("rId11", true), "Beside the picture"),
        paragraph("To ", &linked_picture_run("rId12", false), " the place"),
        format!(
            "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc>\
             <w:tcPr/>{}</w:tc></w:tr></w:tbl>",
            paragraph("Cell ", &linked_picture_run("rId13", false), "")
        ),
        "<w:p><w:bookmarkStart w:id=\"1\" w:name=\"Place\"/><w:r><w:t>The place</w:t></w:r>\
         <w:bookmarkEnd w:id=\"1\"/></w:p>"
            .to_string(),
    ]
    .concat();
    linked_pictures_package(&body)
}

/// The package around `body`, with the relationships [`linked_pictures_docx`]
/// names.
pub fn linked_pictures_package(body: &str) -> Vec<u8> {
    let kind = format!("{R_NS}/hyperlink");
    let link = |id, address: &'static str| (id, kind.as_str(), address, !address.starts_with('#'));
    let [line, float, place, cell, head] = PICTURE_LINKS;
    let image = ("rId5", IMAGE_REL, "media/image1.png", false);
    pictures_package(
        body,
        &paragraph("Head ", &linked_picture_run("rId10", false), ""),
        &[
            link("rId10", line),
            link("rId11", float),
            link("rId12", place),
            link("rId13", cell),
            image,
        ],
        &[link("rId10", head), image],
    )
}

/// A relationship: its id, its type, where it leads, and whether that is
/// outside of the package.
pub type PictureRow<'a> = (&'a str, &'a str, &'a str, bool);

/// A page with `body`, the header `head`, the rows of either and one picture,
/// `word/media/image1.png`.
pub fn pictures_package(
    body: &str,
    head: &str,
    rows: &[PictureRow],
    head_rows: &[PictureRow],
) -> Vec<u8> {
    let ns = format!(
        "xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"{WP_NS}\" xmlns:a=\"{A_NS}\" \
         xmlns:pic=\"{PIC_NS}\""
    );
    let part = |xml: String| {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{xml}")
    };
    let document = part(format!(
        "<w:document {ns}><w:body>{body}<w:sectPr>\
         <w:headerReference w:type=\"default\" r:id=\"rId7\"/>\
         <w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    ));
    let header = part(format!("<w:hdr {ns}>{head}</w:hdr>"));
    let rels = |rows: &[PictureRow]| {
        let mut out = String::from(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
        );
        for (id, kind, target, outside) in rows {
            let target = target.replace('&', "&amp;");
            let mode = match outside {
                true => " TargetMode=\"External\"",
                false => "",
            };
            out +=
                &format!("<Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{target}\"{mode}/>");
        }
        part(out + "</Relationships>")
    };
    let document_rels = rels(&[rows, &[("rId7", HEADER_REL, "header1.xml", false)]].concat());
    let header_rels = rels(head_rows);
    let main = format!("{R_NS}/officeDocument");
    let dot_rels = rels(&[("rId1", &main, "word/document.xml", false)]);
    let wml = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let types = part(format!(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Default Extension=\"png\" ContentType=\"image/png\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"{wml}.document.main+xml\"/>\
         <Override PartName=\"/word/header1.xml\" ContentType=\"{wml}.header+xml\"/></Types>"
    ));
    let png = flag_png();
    zip_entries(vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", document_rels.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
        ("word/_rels/header1.xml.rels", header_rels.as_bytes()),
        ("word/media/image1.png", png.as_slice()),
    ])
}
