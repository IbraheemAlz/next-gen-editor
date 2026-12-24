//! Issue #264 — comments a file brings into a header, a footer, a footnote, an
//! endnote and text boxes, beside one of the body.

use super::{rels, zip_entries};

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_2011: &str = "http://schemas.microsoft.com/office/2011/relationships";
const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

/// The comments of [`story_comments_docx`] and the words they are on: number 2
/// answers number 1, number 3 marks a place in the footer by its reference
/// alone.
pub const STORY_COMMENTS: [(u32, &str); 9] = [
    (0, "body"),
    (1, "head"),
    (2, "head"),
    (3, ""),
    (4, "foot"),
    (5, "end"),
    (6, "boxed"),
    (7, "inner"),
    (8, "cell"),
];

fn reference(id: u32) -> String {
    format!(
        r#"<w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="{id}"/></w:r>"#
    )
}

/// `text` under the comments `ids`, a thread, as Word marks one.
fn under(ids: &[u32], text: &str) -> String {
    let starts: String = (ids.iter())
        .map(|id| format!(r#"<w:commentRangeStart w:id="{id}"/>"#))
        .collect();
    let ends: String = (ids.iter())
        .map(|id| format!(r#"<w:commentRangeEnd w:id="{id}"/>{}"#, reference(*id)))
        .collect();
    format!("{starts}<w:r><w:t>{text}</w:t></w:r>{ends}")
}

fn the(rest: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">the </w:t></w:r>{rest}"#)
}

/// A run with a text box beside the text that holds `blocks`.
fn text_box(name: u32, blocks: &str) -> String {
    format!(
        r#"<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="3" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>2540000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="1270000" cy="635000"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="{name}" name="Text Box {name}"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{blocks}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz"/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#
    )
}

fn part(root: &str, content: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <{root} xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"{REL}\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
         xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
         mc:Ignorable=\"w14\">{content}</{root}>"
    )
}

/// A note part of `kind`: the two separators and note 1, `the …`.
fn notes(kind: &str, rest: &str) -> String {
    let line = |id: i32, line: &str| {
        format!(
            r#"<w:{kind} w:type="{line}" w:id="{id}"><w:p><w:r><w:{line}/></w:r></w:p></w:{kind}>"#
        )
    };
    let note = format!(
        r#"<w:{kind} w:id="1"><w:p><w:r><w:{kind}Ref/></w:r>{}</w:p></w:{kind}>"#,
        the(rest)
    );
    let separators = line(-1, "separator") + &line(0, "continuationSeparator");
    part(&format!("w:{kind}s"), &(separators + &note))
}

/// See [`STORY_COMMENTS`].
pub fn story_comments_docx() -> Vec<u8> {
    let cell = format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p>{}</w:p></w:tc></w:tr></w:tbl>"#,
        the(&under(&[8], "cell"))
    );
    let inner = text_box(9, &format!("<w:p>{}</w:p>", the(&under(&[7], "inner"))));
    let header = part(
        "w:hdr",
        &format!(
            "<w:p>{}</w:p>{cell}<w:p>{inner}</w:p>",
            the(&under(&[1, 2], "head"))
        ),
    );
    let footer = part(
        "w:ftr",
        &format!(
            "<w:p>{}{}<w:r><w:t>end</w:t></w:r></w:p>",
            the(""),
            reference(3)
        ),
    );
    let boxed = text_box(7, &format!("<w:p>{}</w:p>", the(&under(&[6], "boxed"))));
    let document = part(
        "w:document",
        &format!(
            r#"<w:body><w:p>{}<w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:endnoteReference w:id="1"/></w:r></w:p><w:p>{boxed}</w:p><w:sectPr><w:headerReference w:type="default" r:id="rIdH"/><w:footerReference w:type="default" r:id="rIdF"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body>"#,
            the(&under(&[0], "body"))
        ),
    );
    let comments: String = (STORY_COMMENTS.iter())
        .map(|(id, _)| {
            format!(
                r#"<w:comment w:id="{id}" w:author="Reviewer" w:date="2026-12-24T09:00:00Z" w:initials="R"><w:p w14:paraId="0000000{}" w14:textId="77777777"><w:r><w:t>comment {id}</w:t></w:r></w:p></w:comment>"#,
                id + 1
            )
        })
        .collect();
    let extended = concat!(
        r#"<w15:commentsEx xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml">"#,
        r#"<w15:commentEx w15:paraId="00000002" w15:done="0"/>"#,
        r#"<w15:commentEx w15:paraId="00000003" w15:paraIdParent="00000002" w15:done="0"/>"#,
        r#"</w15:commentsEx>"#,
    );
    let parts = [
        ("rIdH", "header1", format!("{REL}/header"), "header"),
        ("rIdF", "footer1", format!("{REL}/footer"), "footer"),
        ("rIdN", "footnotes", format!("{REL}/footnotes"), "footnotes"),
        ("rIdE", "endnotes", format!("{REL}/endnotes"), "endnotes"),
        ("rIdC", "comments", format!("{REL}/comments"), "comments"),
        (
            "rIdX",
            "commentsExtended",
            format!("{REL_2011}/commentsExtended"),
            "commentsExtended",
        ),
    ];
    let overrides: String = (parts.iter())
        .map(|(_, name, _, kind)| {
            format!(r#"<Override PartName="/word/{name}.xml" ContentType="{CT}.{kind}+xml"/>"#)
        })
        .collect();
    let content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{CT}.document.main+xml"/>{overrides}</Types>"#
    );
    let main = format!("{REL}/officeDocument");
    let targets: Vec<String> = parts.iter().map(|p| format!("{}.xml", p.1)).collect();
    let rows: Vec<(&str, &str, &str)> = (parts.iter().zip(&targets))
        .map(|((rid, _, rel, _), target)| (*rid, rel.as_str(), target.as_str()))
        .collect();
    let (footnotes, endnotes) = (
        notes("footnote", &under(&[4], "foot")),
        notes("endnote", &under(&[5], "end")),
    );
    let comments = part("w:comments", &comments);
    let entries = [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", rels(&[("rId1", &main, "word/document.xml")])),
        ("word/document.xml", document),
        ("word/_rels/document.xml.rels", rels(&rows)),
        ("word/header1.xml", header),
        ("word/footer1.xml", footer),
        ("word/footnotes.xml", footnotes),
        ("word/endnotes.xml", endnotes),
        ("word/comments.xml", comments),
        ("word/commentsExtended.xml", extended.to_owned()),
    ];
    zip_entries(
        entries
            .iter()
            .map(|(name, xml)| (*name, xml.as_bytes()))
            .collect(),
    )
}
