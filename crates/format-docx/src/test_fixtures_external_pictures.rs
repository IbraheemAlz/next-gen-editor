//! Issue #225 — pictures that are only linked (Word's "Link to File"): the file
//! is named by a relationship with `TargetMode="External"`.

use super::{IMAGE_REL, PIC_NS, pictures_package};

/// The addresses of [`external_pictures_docx`], as Word writes one of a disk
/// and as a page from the web has them. No program may ever open one.
pub const EXTERNAL_PICTURES: [&str; 3] = [
    "file:///C:\\Users\\writer\\My%20photo.png",
    "https://pictures.example/a/logo.png?v=2&w=1",
    "header.png",
];

/// A `<w:drawing>` of `cx` x `cy` EMU, `floating` or in the line, with the
/// picture `blip` names in its attributes, described as `descr`.
pub fn external_picture_run(blip: &str, [cx, cy]: [i64; 2], descr: &str, floating: bool) -> String {
    let (open, wrap, close) = match floating {
        true => (
            "<wp:anchor distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" \
             simplePos=\"0\" relativeHeight=\"251658240\" behindDoc=\"0\" locked=\"0\" \
             layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
             <wp:positionH relativeFrom=\"column\"><wp:posOffset>2743200</wp:posOffset>\
             </wp:positionH><wp:positionV relativeFrom=\"paragraph\">\
             <wp:posOffset>0</wp:posOffset></wp:positionV>",
            "<wp:wrapSquare wrapText=\"bothSides\"/>",
            "</wp:anchor>",
        ),
        false => (
            "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">",
            "",
            "</wp:inline>",
        ),
    };
    let descr = match descr {
        "" => String::new(),
        text => format!(" descr=\"{text}\""),
    };
    let pic = pic_element(blip, [0, 0, cx, cy]);
    format!(
        "<w:r><w:drawing>{open}<wp:extent cx=\"{cx}\" cy=\"{cy}\"/>{wrap}\
         <wp:docPr id=\"1\" name=\"Picture 1\"{descr}/><a:graphic>\
         <a:graphicData uri=\"{PIC_NS}\">{pic}</a:graphicData></a:graphic>{close}</w:drawing></w:r>"
    )
}

fn pic_element(blip: &str, [x, y, cx, cy]: [i64; 4]) -> String {
    format!(
        "<pic:pic><pic:nvPicPr><pic:cNvPr id=\"1\" name=\"Picture 1\"/><pic:cNvPicPr/>\
         </pic:nvPicPr><pic:blipFill><a:blip {blip}/><a:stretch><a:fillRect/></a:stretch>\
         </pic:blipFill><pic:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/>\
         </a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>"
    )
}

/// One paragraph each: a linked picture in the line; a floating one (named by
/// `r:embed`, as some programs do) that is described; a picture that is linked
/// AND in the file; one in a table; two in a group, the second of them in the
/// file; one in VML. The last one in the header, whose part has rows of its own
/// under the same ids.
pub fn external_pictures_docx() -> Vec<u8> {
    let wide = [1_828_800, 914_400];
    let text = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let linked = external_picture_run("r:link=\"rId10\"", wide, "", false);
    let group = format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"1828800\" cy=\"914400\"/><wp:docPr id=\"5\" name=\"Group 5\"/><a:graphic>\
         <a:graphicData uri=\"{WPG}\"><wpg:wgp xmlns:wpg=\"{WPG}\"><wpg:cNvGrpSpPr/><wpg:grpSpPr>\
         <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1828800\" cy=\"914400\"/>\
         <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"1828800\" cy=\"914400\"/></a:xfrm></wpg:grpSpPr>\
         {}{}</wpg:wgp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
        pic_element("r:link=\"rId11\"", [0, 0, 914_400, 914_400]),
        pic_element("r:embed=\"rId5\"", [914_400, 0, 914_400, 914_400]),
    );
    let vml = "<w:r><w:pict><v:shape xmlns:v=\"urn:schemas-microsoft-com:vml\" id=\"p\" \
               style=\"width:144pt;height:72pt\"><v:imagedata r:id=\"rId11\"/></v:shape></w:pict></w:r>";
    let body = [
        format!("<w:p>{}{linked}{}</w:p>", text("Before "), text(" after")),
        format!(
            "<w:p>{}{}</w:p>",
            external_picture_run("r:embed=\"rId11\"", wide, "The logo", true),
            text("Beside")
        ),
        format!(
            "<w:p>{}</w:p>",
            external_picture_run("r:embed=\"rId5\" r:link=\"rId10\"", wide, "", false)
        ),
        format!(
            "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc>\
             <w:tcPr/><w:p>{linked}</w:p></w:tc></w:tr></w:tbl>"
        ),
        format!("<w:p>{group}</w:p>"),
        format!("<w:p>{vml}</w:p>"),
    ]
    .concat();
    let [disk, web, head] = EXTERNAL_PICTURES;
    pictures_package(
        &body,
        &format!("<w:p>{linked}</w:p>"),
        &[
            ("rId5", IMAGE_REL, "media/image1.png", false),
            ("rId10", IMAGE_REL, disk, true),
            ("rId11", IMAGE_REL, web, true),
        ],
        &[("rId10", IMAGE_REL, head, true)],
    )
}

const WPG: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";
