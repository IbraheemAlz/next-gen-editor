//! Fixture packages synthesized at test time — no binary blobs in the
//! tree. Public (hidden) only so downstream crates' tests (engine-wasm's
//! end-to-end canvas + PDF checks) share them; nothing in the read / write
//! path calls these, so the linker drops them from the wasm artifact.

use std::io::{Cursor, Write};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WP_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const IMAGE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const HEADER_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
const FOOTER_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";

/// One `<w:r><w:drawing><wp:inline>` picture referencing `rel_id`, 1" × ½".
pub fn inline_picture_run(rel_id: &str) -> String {
    format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"914400\" cy=\"457200\"/><wp:docPr id=\"1\" name=\"Picture\"/>\
         <a:graphic><a:graphicData uri=\"{PIC_NS}\"><pic:pic>\
         <pic:nvPicPr><pic:cNvPr id=\"1\" name=\"p\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"{rel_id}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"914400\" cy=\"457200\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>\
         </pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    )
}

fn ns_decls() -> String {
    format!(
        "xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"{WP_NS}\" xmlns:a=\"{A_NS}\" xmlns:pic=\"{PIC_NS}\""
    )
}

fn rels(rows: &[(&str, &str, &str)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for (id, ty, target) in rows {
        out.push_str(&format!(
            "<Relationship Id=\"{id}\" Type=\"{ty}\" Target=\"{target}\"/>"
        ));
    }
    out.push_str("</Relationships>");
    out
}

/// Issue #188 — a package whose body, header and footer parts each
/// declare the SAME relationship id `rId5` for a picture:
///
/// * `word/_rels/document.xml.rels`: `rId5` → `media/image1.jpeg`
///   (`body_image`), plus `rId7` → `header1.xml`, `rId8` → `footer1.xml`;
/// * `word/_rels/header1.xml.rels`: `rId5` → `media/image2.jpeg`
///   (`header_image`) — a DIFFERENT picture under the same id;
/// * `word/_rels/footer1.xml.rels`: `rId5` → `/word/media/image1.jpeg`
///   (absolute form) — the body's picture again, so an identical target
///   must dedupe into one media entry.
///
/// Every part holds one paragraph: a label (`Body ` / `Header ` /
/// `Footer `) followed by one inline picture `r:embed="rId5"`.
pub fn part_scoped_media_docx(body_image: &[u8], header_image: &[u8]) -> Vec<u8> {
    let ns = ns_decls();
    let pic = inline_picture_run("rId5");
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document {ns}><w:body>\
         <w:p><w:r><w:t xml:space=\"preserve\">Body </w:t></w:r>{pic}</w:p>\
         <w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId7\"/>\
         <w:footerReference w:type=\"default\" r:id=\"rId8\"/>\
         <w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>"
    );
    let header = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:hdr {ns}><w:p><w:r><w:t xml:space=\"preserve\">Header </w:t></w:r>{pic}</w:p></w:hdr>"
    );
    let footer = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:ftr {ns}><w:p><w:r><w:t xml:space=\"preserve\">Footer </w:t></w:r>{pic}</w:p></w:ftr>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
<Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[
        ("rId5", IMAGE_REL, "media/image1.jpeg"),
        ("rId7", HEADER_REL, "header1.xml"),
        ("rId8", FOOTER_REL, "footer1.xml"),
    ]);
    let header_rels = rels(&[("rId5", IMAGE_REL, "media/image2.jpeg")]);
    let footer_rels = rels(&[("rId5", IMAGE_REL, "/word/media/image1.jpeg")]);

    let entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
        ("word/_rels/header1.xml.rels", header_rels.as_bytes()),
        ("word/footer1.xml", footer.as_bytes()),
        ("word/_rels/footer1.xml.rels", footer_rels.as_bytes()),
        ("word/media/image1.jpeg", body_image),
        ("word/media/image2.jpeg", header_image),
    ];
    zip_entries(entries)
}

/// Issue #352 — four single-line paragraphs on a plain A4 page, each with
/// a 3 pt red border on ONE logical/physical edge:
///
/// 0. LTR, `<w:start>`   → painted on the LEFT
/// 1. RTL (`<w:bidi/>`), `<w:start>` → painted on the RIGHT
/// 2. RTL, `<w:end>`     → painted on the LEFT
/// 3. RTL, physical `<w:left>` → painted on the LEFT (legacy spelling,
///    unchanged by #352)
pub fn paragraph_start_end_borders_docx() -> Vec<u8> {
    let ns = ns_decls();
    let bdr = |edge: &str| {
        format!(
            "<w:pBdr><w:{edge} w:val=\"single\" w:sz=\"24\" w:space=\"4\" w:color=\"FF0000\"/></w:pBdr>"
        )
    };
    let para = |edge: &str, rtl: bool, text: &str| {
        format!(
            "<w:p><w:pPr>{}{}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>",
            bdr(edge),
            if rtl { "<w:bidi/>" } else { "" },
        )
    };
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document {ns}><w:body>{}{}{}{}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>",
        para("start", false, "LTR start"),
        para("start", true, "RTL start"),
        para("end", true, "RTL end"),
        para("left", true, "RTL left"),
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
    ];
    zip_entries(entries)
}

/// Issue #221 — a minimal one-paragraph package whose `<w:sectPr>` is
/// entirely empty: no `<w:pgSz>` at all (ECMA-376 requires it, but real
/// "wild" documents skip it — issue #109's original finding). Deliberately
/// NOT added to `crates/format-docx/tests/fixtures/` — issue #109 pinned
/// an explicit A4 `<w:pgSz>` onto every fixture in that shared corpus
/// specifically so `tools/roundtrip --fixtures` never silently exercises
/// the reader's fallback path (see `tools/roundtrip/src/main.rs`'s
/// `A4_SECT_PR_EXPLICIT` doc comment). This fixture exists to prove the
/// opposite: that a host's chosen `engine::DefaultPageSize`, threaded
/// through the bridge `OpenDocument.defaults` surface, reaches
/// `read_docx_with_settings`'s fallback end to end.
pub fn no_pgsz_docx(paragraph_text: &str) -> Vec<u8> {
    let ns = ns_decls();
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document {ns}><w:body>\
         <w:p><w:r><w:t xml:space=\"preserve\">{paragraph_text}</w:t></w:r></w:p>\
         <w:sectPr/></w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[]);

    let entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ];
    zip_entries(entries)
}

/* ------------------------------------------------------------------ */
/* Issue #348 — hostile packages                                       */
/* ------------------------------------------------------------------ */

/// A package holding `document_xml` (a full `word/document.xml`, prolog
/// and root included) plus every `(name, bytes)` of `extra`, all deflated.
pub fn package_with_document_xml(document_xml: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    package_with_document_xml_bytes(document_xml.as_bytes(), extra)
}

/// [`package_with_document_xml`] for raw `word/document.xml` bytes —
/// issue #358's hostile parts need bytes that are not valid UTF-8.
pub fn package_with_document_xml_bytes(document_xml: &[u8], extra: &[(&str, &[u8])]) -> Vec<u8> {
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[]);
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document_xml),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ];
    entries.extend_from_slice(extra);
    zip_entries(entries)
}

/// `word/document.xml` with `body` (block content) under the stock root
/// (`w`, `r`, `wp`, `a`, `pic` bound) and an empty trailing `<w:sectPr/>`.
pub fn document_xml_with_body(body: &str) -> String {
    let ns = ns_decls();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document {ns}><w:body>{body}<w:sectPr/></w:body></w:document>"
    )
}

/// Issue #348 — `docx` with the central-directory record of `entry`
/// re-declared as `declared` uncompressed bytes through a ZIP64 extended
/// information extra field (the 32-bit field becomes the `0xFFFFFFFF`
/// sentinel). The entry's real data is untouched: only the size the
/// directory CLAIMS changes — the lie a reader must never allocate from.
pub fn with_declared_entry_size(docx: &[u8], entry: &str, declared: u64) -> Vec<u8> {
    let u16_at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let eocd = docx.len() - 22;
    assert_eq!(u32_at(docx, eocd), 0x0605_4b50, "end of central directory");
    let cd_size = u32_at(docx, eocd + 12) as usize;
    let cd_off = u32_at(docx, eocd + 16) as usize;
    let mut out = docx[..cd_off].to_vec();
    let mut cd = Vec::with_capacity(cd_size + 12);
    let mut p = cd_off;
    while p < cd_off + cd_size {
        assert_eq!(u32_at(docx, p), 0x0201_4b50, "central directory record");
        let name_len = u16_at(docx, p + 28);
        let extra_len = u16_at(docx, p + 30);
        let comment_len = u16_at(docx, p + 32);
        let rec_len = 46 + name_len + extra_len + comment_len;
        let mut rec = docx[p..p + rec_len].to_vec();
        if &docx[p + 46..p + 46 + name_len] == entry.as_bytes() {
            rec[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
            let mut zip64 = vec![0x01, 0x00, 0x08, 0x00];
            zip64.extend_from_slice(&declared.to_le_bytes());
            rec.splice(46 + name_len..46 + name_len, zip64);
            rec[30..32].copy_from_slice(&((extra_len + 12) as u16).to_le_bytes());
        }
        cd.extend_from_slice(&rec);
        p += rec_len;
    }
    let new_cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);
    let mut tail = docx[eocd..].to_vec();
    tail[12..16].copy_from_slice(&new_cd_size.to_le_bytes());
    out.extend_from_slice(&tail);
    out
}

/// Issue #348 — a one-paragraph document (`small`) whose
/// `word/document.xml` directory record declares `declared` uncompressed
/// bytes (see [`with_declared_entry_size`]).
pub fn lying_size_docx(declared: u64) -> Vec<u8> {
    let docx = package_with_document_xml(
        &document_xml_with_body("<w:p><w:r><w:t>small</w:t></w:r></w:p>"),
        &[],
    );
    with_declared_entry_size(&docx, "word/document.xml", declared)
}

/// Issue #348 — a compression bomb: a valid one-paragraph document plus a
/// `word/media/bomb.bin` part of `zero_bytes` zeros (deflate shrinks it
/// roughly 1000:1).
pub fn compressible_bomb_docx(zero_bytes: usize) -> Vec<u8> {
    let zeros = vec![0u8; zero_bytes];
    package_with_document_xml(
        &document_xml_with_body("<w:p><w:r><w:t>bomb</w:t></w:r></w:p>"),
        &[("word/media/bomb.bin", &zeros)],
    )
}

/// Issue #348 — `depth` block-level content controls nested inside each
/// other around one paragraph (`deep`).
pub fn nested_sdt_docx(depth: usize) -> Vec<u8> {
    let mut body = String::with_capacity(depth * 48 + 64);
    for _ in 0..depth {
        body.push_str("<w:sdt><w:sdtContent>");
    }
    body.push_str("<w:p><w:r><w:t>deep</w:t></w:r></w:p>");
    for _ in 0..depth {
        body.push_str("</w:sdtContent></w:sdt>");
    }
    package_with_document_xml(&document_xml_with_body(&body), &[])
}

/// Issue #351 — an `<mc:AlternateContent>` text box as Word writes one: a
/// DrawingML `wps` text box in the `<mc:Choice Requires="{requires}">`
/// (story text `choice story`) and its VML `<w:pict><v:textbox>` duplicate
/// in the `<mc:Fallback>` (story text `fallback story`). The `mc`, `wp`,
/// `a`, `wps` and `v` prefixes must be bound on the part root.
pub fn alternate_content_text_box(requires: &str) -> String {
    format!(
        concat!(
            r#"<mc:AlternateContent><mc:Choice Requires="{requires}"><w:drawing>"#,
            r#"<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" "#,
            r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="914400" cy="457200"/><wp:wrapNone/><wp:docPr id="1" name="Text Box 1"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>choice story</w:t></w:r></w:p></w:txbxContent></wps:txbx>"#,
            r#"<wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
            r##"<mc:Fallback><w:pict><v:shape id="s1" type="#_x0000_t202" style="position:absolute;width:72pt;height:36pt">"##,
            r#"<v:textbox><w:txbxContent><w:p><w:r><w:t>fallback story</w:t></w:r></w:p></w:txbxContent></v:textbox>"#,
            r#"</v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#,
        ),
        requires = requires
    )
}

/// Issue #348 — `depth` tables nested cell-in-cell, the innermost cell
/// holding the paragraph `deep`; every enclosing cell ends with the
/// paragraph ECMA-376 requires after a nested table.
pub fn nested_tables_docx(depth: usize) -> Vec<u8> {
    let open = "<w:tbl><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr><w:tc>";
    let close = "<w:p/></w:tc></w:tr></w:tbl>";
    let mut body = String::new();
    for _ in 0..depth {
        body.push_str(open);
    }
    body.push_str("<w:p><w:r><w:t>deep</w:t></w:r></w:p>");
    for _ in 0..depth {
        body.push_str(close);
    }
    body.push_str("<w:p/>");
    package_with_document_xml(&document_xml_with_body(&body), &[])
}

/// Deflated zip of `entries`, in order.
pub fn zip_entries(entries: Vec<(&str, &[u8])>) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();
    {
        let mut zip = ZipWriter::new(Cursor::new(&mut buf));
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            zip.start_file(name, opts).expect("zip entry");
            zip.write_all(bytes).expect("zip write");
        }
        zip.finish().expect("zip finish");
    }
    buf
}

/// A minimal package (no styles part) whose `<w:body>` holds `body` plus an
/// A4 `<w:sectPr>`. Downstream crates' tests build small hand-written
/// documents with it.
pub fn docx_with_body(body: &str) -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>\
         </w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ])
}

/// Issue #359 — paragraph 0 of [`complex_script_size_docx`]: ONE run
/// (`w:sz="22" w:szCs="28"`) mixing Latin and Arabic words, long enough to
/// wrap. It is not marked right-to-left, so Word lays all of it out at the
/// `w:sz` (issue #852).
pub const CS_SIZE_MIXED_TEXT: &str = "Latin words stay at eleven points while \
النص العربي يكبر إلى أربعة عشر نقطة inside the very same run, and every line \
break follows both sizes at once كما يفعل وورد تماما when the run mixes scripts.";

/// Issue #359 — paragraph 1: a `<w:rtl/>` run — every character, the
/// digits and the Latin word included, takes `w:szCs`.
pub const CS_SIZE_RTL_TEXT: &str = "صدر الإصدار 2026 باسم Engine للمرة الأولى";

/// Issue #359 — paragraph 2: only `<w:sz w:val="22"/>` on an unmarked run;
/// the `w:szCs` the docDefaults cascade (16 pt) waits for marked text.
pub const CS_SIZE_CASCADE_TEXT: &str = "Only w:sz here: العربية تأخذ حجم القالب";

/// Issue #359 — the mixed-size complex-script fixture: docDefaults
/// `w:sz="24"` / `w:szCs="32"`, then the three paragraphs above (an LTR
/// mixed run at 11 / 14 pt, an RTL `<w:rtl/>` run at 11 / 14 pt, a run
/// with only `w:sz="22"`), A4 with 1-inch margins. Hand-written OOXML in
/// Word's own shape; the source of `tools/roundtrip`'s
/// `complex_script_size.docx` and the engine-wasm layout pin.
pub fn complex_script_size_docx() -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\"><w:body>\
         <w:p><w:r><w:rPr><w:sz w:val=\"22\"/><w:szCs w:val=\"28\"/></w:rPr>\
         <w:t xml:space=\"preserve\">{CS_SIZE_MIXED_TEXT}</w:t></w:r></w:p>\
         <w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:sz w:val=\"22\"/><w:szCs w:val=\"28\"/>\
         <w:rtl/></w:rPr><w:t xml:space=\"preserve\">{CS_SIZE_RTL_TEXT}</w:t></w:r></w:p>\
         <w:p><w:r><w:rPr><w:sz w:val=\"22\"/></w:rPr>\
         <w:t xml:space=\"preserve\">{CS_SIZE_CASCADE_TEXT}</w:t></w:r></w:p>\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>\
         </w:body></w:document>"
    );
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:styles xmlns:w=\"{W_NS}\"><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:sz w:val=\"24\"/><w:szCs w:val=\"32\"/></w:rPr></w:rPrDefault>\
         </w:docDefaults></w:styles>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml",
    )]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ])
}

/* ============================================================
Issue #355 — theme fixtures. Our own XML (no part copied from a
Word package): the structure of Word's stock "Office" theme (2013+)
with its documented font and colour values.
============================================================ */

/// Relationship type of a theme part.
pub const THEME_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
/// Relationship type of the settings part.
pub const SETTINGS_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";

/// A theme part with the given body (`minor`) / heading (`major`) fonts —
/// `(latin, arab)` typefaces per collection — laid out the way Word writes
/// its stock theme (empty `a:ea` / `a:cs`, the complex-script and East
/// Asian faces per script), with Word's stock colour scheme.
/// [`word_default_theme_xml`] is the stock instance.
pub fn theme_xml(minor: (&str, &str), major: (&str, &str)) -> String {
    let collection = |tag: &str, (latin, arab): (&str, &str), cjk: &str| {
        format!(
            "<a:{tag}><a:latin typeface=\"{latin}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>\
             <a:font script=\"Jpan\" typeface=\"{cjk}\"/><a:font script=\"Arab\" typeface=\"{arab}\"/>\
             <a:font script=\"Hebr\" typeface=\"{arab}\"/><a:font script=\"Thai\" typeface=\"Tahoma\"/></a:{tag}>"
        )
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <a:theme xmlns:a=\"{A_NS}\" name=\"Office Theme\"><a:themeElements>\
         <a:clrScheme name=\"Office\">\
         <a:dk1><a:sysClr val=\"windowText\" lastClr=\"000000\"/></a:dk1>\
         <a:lt1><a:sysClr val=\"window\" lastClr=\"FFFFFF\"/></a:lt1>\
         <a:dk2><a:srgbClr val=\"44546A\"/></a:dk2><a:lt2><a:srgbClr val=\"E7E6E6\"/></a:lt2>\
         <a:accent1><a:srgbClr val=\"4472C4\"/></a:accent1><a:accent2><a:srgbClr val=\"ED7D31\"/></a:accent2>\
         <a:accent3><a:srgbClr val=\"A5A5A5\"/></a:accent3><a:accent4><a:srgbClr val=\"FFC000\"/></a:accent4>\
         <a:accent5><a:srgbClr val=\"5B9BD5\"/></a:accent5><a:accent6><a:srgbClr val=\"70AD47\"/></a:accent6>\
         <a:hlink><a:srgbClr val=\"0563C1\"/></a:hlink><a:folHlink><a:srgbClr val=\"954F72\"/></a:folHlink>\
         </a:clrScheme><a:fontScheme name=\"Office\">{major}{minor}</a:fontScheme>\
         <a:fmtScheme name=\"Office\"><a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         </a:fillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>",
        major = collection("majorFont", major, "游ゴシック Light"),
        minor = collection("minorFont", minor, "游明朝"),
    )
}

/// Word's stock theme fonts: Calibri / Calibri Light for Latin, Arial /
/// Times New Roman for Arabic (`+Body CS` / `+Headings CS`).
pub fn word_default_theme_xml() -> String {
    theme_xml(("Calibri", "Arial"), ("Calibri Light", "Times New Roman"))
}

/// The `<w:settings>` Word writes beside a theme: `<w:themeFontLang>`
/// (here with an Arabic `w:bidi`) and the identity `<w:clrSchemeMapping>`.
pub fn theme_settings_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:settings xmlns:w=\"{W_NS}\"><w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"720\"/>\
         <w:themeFontLang w:val=\"en-US\" w:bidi=\"ar-SA\"/>\
         <w:clrSchemeMapping w:bg1=\"light1\" w:t1=\"dark1\" w:bg2=\"light2\" w:t2=\"dark2\" \
         w:accent1=\"accent1\" w:accent2=\"accent2\" w:accent3=\"accent3\" w:accent4=\"accent4\" \
         w:accent5=\"accent5\" w:accent6=\"accent6\" w:hyperlink=\"hyperlink\" \
         w:followedHyperlink=\"followedHyperlink\"/></w:settings>"
    )
}

/// Add a theme part (and optionally a settings part) to a package such as
/// a `build_minimal_docx` output: the parts are appended under Word's
/// names, related from `word/_rels/document.xml.rels` and declared in
/// `[Content_Types].xml`. Every other entry keeps its bytes and order.
pub fn with_theme_parts(docx: &[u8], theme_xml: &str, settings_xml: Option<&str>) -> Vec<u8> {
    use std::io::Read;
    let mut zin = zip::ZipArchive::new(Cursor::new(docx)).expect("read package");
    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(zin.len() + 2);
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).expect("zip entry");
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).expect("read entry");
        entries.push((f.name().to_owned(), buf));
    }
    let insert_before = |xml: &[u8], close: &str, add: &str| -> Vec<u8> {
        let xml = std::str::from_utf8(xml).expect("utf8 part");
        let at = xml.rfind(close).expect("closing tag");
        format!("{}{add}{}", &xml[..at], &xml[at..]).into_bytes()
    };
    for (name, buf) in &mut entries {
        if name == "word/_rels/document.xml.rels" {
            let mut add = format!(
                "<Relationship Id=\"rIdTheme1\" Type=\"{THEME_REL}\" Target=\"theme/theme1.xml\"/>"
            );
            if settings_xml.is_some() {
                add.push_str(&format!(
                    "<Relationship Id=\"rIdSettings1\" Type=\"{SETTINGS_REL}\" Target=\"settings.xml\"/>"
                ));
            }
            *buf = insert_before(buf, "</Relationships>", &add);
        } else if name == "[Content_Types].xml" {
            let mut add = String::from(
                "<Override PartName=\"/word/theme/theme1.xml\" \
                 ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>",
            );
            if settings_xml.is_some() {
                add.push_str(
                    "<Override PartName=\"/word/settings.xml\" \
                     ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>",
                );
            }
            *buf = insert_before(buf, "</Types>", &add);
        }
    }
    entries.push((
        "word/theme/theme1.xml".into(),
        theme_xml.as_bytes().to_vec(),
    ));
    if let Some(s) = settings_xml {
        entries.push(("word/settings.xml".into(), s.as_bytes().to_vec()));
    }
    let mut out: Vec<u8> = Vec::new();
    {
        let mut zip = ZipWriter::new(Cursor::new(&mut out));
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in &entries {
            zip.start_file(name.as_str(), opts).expect("zip entry");
            zip.write_all(bytes).expect("zip write");
        }
        zip.finish().expect("zip finish");
    }
    out
}

/// Text of [`theme_fonts_docx`]'s paragraphs, in order.
pub const THEME_FIXTURE_TEXTS: [&str; 4] = [
    "Theme heading عنوان السمة",
    "Body text in the minor font, explicit Amiri, then the theme again.",
    "نص عربي بخط السمة بخط العناوين.",
    "Accent two and soft text.",
];

/// Issue #355 — a Word default-template document over `theme_xml`, built
/// with [`crate::writer::build_minimal_docx`] + [`with_theme_parts`]:
///
/// * docDefaults bind every slot to the body font (`minorHAnsi` ×
///   ascii / hAnsi, `minorEastAsia`, `minorBidi`) at 11 pt — Word's own
///   `w:rPrDefault`, so body text names no font at all;
/// * `Heading1` rebinds them to the heading font (`major*`), bold 16 pt,
///   coloured `accent1` shaded `BF` (cached `2F5496`);
/// * paragraph 0 is a mixed Latin + Arabic heading; paragraph 1 Latin
///   body text with one run naming Amiri explicitly (`w:ascii` / `w:hAnsi`
///   / `w:cs`); paragraph 2 an RTL Arabic paragraph with one run rebinding
///   only its complex-script slot (`w:cstheme="majorBidi"`); paragraph 3
///   theme-coloured runs (`accent2`; `text1` tinted `A6`, cached
///   `595959`).
///
/// Settings: `<w:themeFontLang w:bidi="ar-SA">` and the identity
/// `<w:clrSchemeMapping>` ([`theme_settings_xml`]).
pub fn theme_fonts_docx(theme_xml: &str) -> Vec<u8> {
    use engine::{FontBinding, RunFontBindings, SpanStyle, StyleRun, ThemeColorRef};
    let bind = |v: &str| Some(FontBinding::Theme(v.into()));
    let slots = |latin: &str, ea: &str, cs: &str| {
        Some(Box::new(RunFontBindings {
            ascii: bind(latin),
            h_ansi: bind(latin),
            east_asia: bind(ea),
            cs: bind(cs),
        }))
    };
    let theme_color = |color: &str, tint: Option<&str>, shade: Option<&str>| {
        Some(Box::new(ThemeColorRef {
            color: color.into(),
            tint: tint.map(Into::into),
            shade: shade.map(Into::into),
        }))
    };
    /* A run over the first occurrence of `needle` in `text`. */
    let run = |text: &str, needle: &str, style: SpanStyle| {
        let start = text.find(needle).expect("needle") as u32;
        StyleRun {
            start,
            end: start + needle.len() as u32,
            style,
        }
    };
    let [heading, body, arabic, colours] = THEME_FIXTURE_TEXTS;
    let paras = [
        engine::Paragraph {
            text: heading.into(),
            style_id: Some("Heading1".into()),
            ..Default::default()
        },
        engine::Paragraph {
            text: body.into(),
            /* Issue #249 — both script slots, as the toolbar names them
            (`w:ascii` / `w:hAnsi` / `w:cs`). */
            spans: vec![run(
                body,
                "explicit Amiri",
                SpanStyle {
                    font_family: Some(engine::FontFamily::Amiri),
                    ..Default::default()
                }
                .with_cs_twins(),
            )],
            ..Default::default()
        },
        engine::Paragraph {
            text: arabic.into(),
            props: engine::ParaProperties {
                direction: Some(engine::TextDirection::Rtl),
                ..Default::default()
            },
            spans: vec![run(
                arabic,
                "بخط العناوين",
                SpanStyle {
                    font_bindings: Some(Box::new(RunFontBindings {
                        cs: bind("majorBidi"),
                        ..Default::default()
                    })),
                    ..Default::default()
                },
            )],
            ..Default::default()
        },
        engine::Paragraph {
            text: colours.into(),
            spans: vec![
                run(
                    colours,
                    "Accent two",
                    SpanStyle {
                        color: Some([0xED, 0x7D, 0x31, 255]),
                        color_theme: theme_color("accent2", None, None),
                        ..Default::default()
                    },
                ),
                run(
                    colours,
                    "soft text",
                    SpanStyle {
                        color: Some([0x59, 0x59, 0x59, 255]),
                        color_theme: theme_color("text1", Some("A6"), None),
                        ..Default::default()
                    },
                ),
            ],
            ..Default::default()
        },
    ];
    /* Issue #852 — the Arabic runs are marked, as Word marks them. */
    let paras = paras.map(engine::Paragraph::with_typed_marks);
    let mut doc = engine::DocumentTree::from_rich_paragraphs(paras);
    /* Issues #359 / #104 — every size / bold below names both script
    slots (`w:sz` + `w:szCs`, `w:b` + `w:bCs`), as Word's template does. */
    doc.style_run_defaults = SpanStyle {
        font_size: Some(11.0),
        font_size_cs: Some(11.0),
        font_theme: Some("minorHAnsi".into()),
        font_bindings: slots("minorHAnsi", "minorEastAsia", "minorBidi"),
        ..Default::default()
    };
    doc.styles.insert(
        "Heading1".into(),
        engine::ParagraphStyle {
            id: "Heading1".into(),
            name: "heading 1".into(),
            run: SpanStyle {
                bold: Some(true),
                bold_cs: Some(true),
                font_size: Some(16.0),
                font_size_cs: Some(16.0),
                color: Some([0x2F, 0x54, 0x96, 255]),
                color_theme: theme_color("accent1", None, Some("BF")),
                font_theme: Some("majorHAnsi".into()),
                font_bindings: slots("majorHAnsi", "majorEastAsia", "majorBidi"),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    /* `build_minimal_docx` writes `word/styles.xml` from the table only
    for a dirty one. */
    doc.styles_dirty = true;
    let base = crate::writer::build_minimal_docx(&doc).expect("minimal package");
    with_theme_parts(&base, theme_xml, Some(&theme_settings_xml()))
}

/// [`theme_fonts_docx`] over Word's stock theme ([`word_default_theme_xml`]):
/// Calibri / Calibri Light, Arabic in Arial / Times New Roman.
pub fn theme_word_default_docx() -> Vec<u8> {
    theme_fonts_docx(&word_default_theme_xml())
}

/// [`theme_fonts_docx`] over a theme whose faces the editor ships, so the
/// resolution is visible on canvas: body Latin in Liberation Sans, body
/// Arabic in Noto Naskh Arabic, headings in Amiri (both scripts).
pub fn theme_loaded_faces_docx() -> Vec<u8> {
    theme_fonts_docx(&theme_xml(
        ("Liberation Sans", "Noto Naskh Arabic"),
        ("Amiri", "Amiri"),
    ))
}

/// Text of [`substitution_fonts_docx`]'s paragraphs, in order.
pub const SUBSTITUTION_FIXTURE_TEXTS: [&str; 4] = [
    "Calibri and Simplified Arabic",
    "This paragraph names Calibri, a face the editor does not ship. It is laid out \
     with Carlito, Calibri's metric-compatible clone, so its line breaks and its \
     page count follow the document as Word lays it out, instead of drifting with \
     whatever face the script fallback happens to pick.",
    "هذه الفقرة مكتوبة بخط العربية المبسطة الذي لا يشحنه المحرر، فتعرض بخط نسخ بديل \
     قريب من شكله، وتبقى المسافات بين الأسطر محسوبة من مقاييس الخط كما يحسبها وورد.",
    "English words and كلمات عربية share one paragraph here.",
];

/// Issue #329 — a Word-shaped document that names two faces the editor does
/// not ship, directly (no theme): docDefaults `<w:rFonts w:ascii="Calibri"
/// w:hAnsi="Calibri" w:cs="Simplified Arabic"/>`, `w:sz="22"` /
/// `w:szCs="28"` (11 pt Latin, 14 pt Arabic, as Arabic templates set them)
/// and Word 2013's Normal spacing (`w:after="160"`, `w:line="259"`
/// `lineRule="auto"`), on an explicit A4 page with 1-inch margins (so a
/// differential run against LibreOffice compares the same page). Paragraph
/// 0 is a bold 16 pt heading, 1 English body text, 2 an RTL Arabic
/// paragraph, 3 a mixed one. The editor lays the Latin text out in
/// Carlito (Calibri's metric clone) and the Arabic in Noto Naskh Arabic
/// (Simplified Arabic's closest shipped style), with Word's font-derived
/// line pitch.
pub fn substitution_fonts_docx() -> Vec<u8> {
    use engine::{FontFamily, SpanStyle};
    let [heading, body, arabic, mixed] = SUBSTITUTION_FIXTURE_TEXTS;
    let paras = [
        engine::Paragraph {
            text: heading.into(),
            style_id: Some("Heading1".into()),
            ..Default::default()
        },
        engine::Paragraph {
            text: body.into(),
            ..Default::default()
        },
        engine::Paragraph {
            text: arabic.into(),
            props: engine::ParaProperties {
                direction: Some(engine::TextDirection::Rtl),
                ..Default::default()
            },
            ..Default::default()
        },
        engine::Paragraph {
            text: mixed.into(),
            ..Default::default()
        },
    ];
    /* Issue #852 — the Arabic runs are marked, as Word marks them. */
    let paras = paras.map(engine::Paragraph::with_typed_marks);
    let mut doc = engine::DocumentTree::from_rich_paragraphs(paras);
    doc.style_run_defaults = SpanStyle {
        font_family: FontFamily::from_display_name("Calibri"),
        font_family_cs: FontFamily::from_display_name("Simplified Arabic"),
        font_size: Some(11.0),
        font_size_cs: Some(14.0),
        ..Default::default()
    };
    doc.style_defaults = engine::ParaProperties {
        spacing: engine::Spacing {
            before_twips: 0,
            after_twips: 160,
        },
        line_height: Some(engine::LineHeight::Auto { twips: 259 }),
        ..Default::default()
    };
    doc.styles.insert(
        "Heading1".into(),
        engine::ParagraphStyle {
            id: "Heading1".into(),
            name: "heading 1".into(),
            run: SpanStyle {
                bold: Some(true),
                bold_cs: Some(true),
                font_size: Some(16.0),
                font_size_cs: Some(16.0),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    doc.styles_dirty = true;
    let base = crate::writer::build_minimal_docx(&doc).expect("minimal package");
    rewrite_document_xml(&base, |xml| {
        assert!(xml.contains("<w:sectPr/>"), "bare sectPr expected");
        xml.replacen(
            "<w:sectPr/>",
            "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
             <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
             w:header=\"720\" w:footer=\"720\"/></w:sectPr>",
            1,
        )
    })
}

/// Rewrite a package's `word/document.xml` through `f`; every other entry
/// keeps its bytes and order.
fn rewrite_document_xml(docx: &[u8], f: impl Fn(&str) -> String) -> Vec<u8> {
    use std::io::Read;
    let mut zin = zip::ZipArchive::new(Cursor::new(docx)).expect("read package");
    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(zin.len());
    for i in 0..zin.len() {
        let mut file = zin.by_index(i).expect("zip entry");
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).expect("read entry");
        let name = file.name().to_owned();
        if name == "word/document.xml" {
            buf = f(std::str::from_utf8(&buf).expect("utf8 document.xml")).into_bytes();
        }
        entries.push((name, buf));
    }
    zip_entries(
        entries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect(),
    )
}

/// Issue #395 — the `Title` style of Word 2007's default template, as the
/// corpus carries it (`docx4j-sample-docs/toc.docx`, `Headers.docx`,
/// `sample-docx.docx`, `Symbols.docx`, `ArialUnicodeMS.docx`): a bottom
/// border in accent 1 (theme references kept; the fixture ships no theme
/// part, so `w:color` is what paints).
pub const WORD_TITLE_STYLE: &str = "<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/>\
<w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:link w:val=\"TitleChar\"/><w:qFormat/><w:rsid w:val=\"00C33400\"/>\
<w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"4\" w:color=\"4F81BD\" w:themeColor=\"accent1\"/></w:pBdr>\
<w:spacing w:after=\"300\"/><w:contextualSpacing/></w:pPr>\
<w:rPr><w:color w:val=\"17365D\" w:themeColor=\"text2\" w:themeShade=\"BF\"/><w:spacing w:val=\"5\"/><w:kern w:val=\"28\"/>\
<w:sz w:val=\"52\"/><w:szCs w:val=\"52\"/></w:rPr></w:style>";

/// Issue #395 — paragraph borders defined on STYLES, one paragraph each
/// (A4, 72 pt margins; red `FF0000` and blue `0000FF` 3 pt strokes):
///
/// 0. `Title` ([`WORD_TITLE_STYLE`]) → bottom border, `4F81BD`
/// 1. `Box` (basedOn `BoxBase`: top + bottom red; adds left red) → top,
///    bottom and left — per-edge `basedOn` cascade
/// 2. `Box` + direct `<w:top w:val="nil"/>` → bottom and left only
/// 3. `StartRule` (`<w:start>` blue, no bidi) → blue LEFT
/// 4. `StartRule` + direct `<w:bidi/>` → blue RIGHT (the style's logical
///    edge resolves against the PARAGRAPH's direction)
/// 5. `RtlRule` (`<w:bidi/>` + `<w:start>` blue) → blue RIGHT
/// 6. `RtlRule` + direct `<w:bidi w:val="0"/>` → blue LEFT
pub fn styled_paragraph_borders_docx() -> Vec<u8> {
    let ns = ns_decls();
    let edge = |name: &str, color: &str| {
        format!("<w:{name} w:val=\"single\" w:sz=\"24\" w:space=\"4\" w:color=\"{color}\"/>")
    };
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:styles xmlns:w=\"{W_NS}\">\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
         {WORD_TITLE_STYLE}\
         <w:style w:type=\"paragraph\" w:styleId=\"BoxBase\"><w:name w:val=\"Box Base\"/><w:basedOn w:val=\"Normal\"/>\
         <w:pPr><w:pBdr>{}{}</w:pBdr></w:pPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Box\"><w:name w:val=\"Box\"/><w:basedOn w:val=\"BoxBase\"/>\
         <w:pPr><w:pBdr>{}</w:pBdr></w:pPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"StartRule\"><w:name w:val=\"Start Rule\"/><w:basedOn w:val=\"Normal\"/>\
         <w:pPr><w:pBdr>{}</w:pBdr></w:pPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"RtlRule\"><w:name w:val=\"RTL Rule\"/><w:basedOn w:val=\"Normal\"/>\
         <w:pPr><w:pBdr>{}</w:pBdr><w:bidi/></w:pPr></w:style>\
         </w:styles>",
        edge("top", "FF0000"),
        edge("bottom", "FF0000"),
        edge("left", "FF0000"),
        edge("start", "0000FF"),
        edge("start", "0000FF"),
    );
    let para = |style: &str, direct: &str, text: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/>{direct}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document {ns}><w:body>{}{}{}{}{}{}{}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>",
        para("Title", "", "Title"),
        para("Box", "", "boxed"),
        para("Box", "<w:pBdr><w:top w:val=\"nil\"/></w:pBdr>", "no top"),
        para("StartRule", "", "LTR start"),
        para("StartRule", "<w:bidi/>", "RTL start"),
        para("RtlRule", "", "RTL style start"),
        para("RtlRule", "<w:bidi w:val=\"0\"/>", "LTR override"),
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml",
    )]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
    ])
}

/// Issue #367 — the paragraph texts of [`section_break_revision_docx`].
pub const SECTION_BREAK_TEXTS: [&str; 3] = [
    "The first section ends here",
    "The second section",
    "and its last paragraph",
];

/// Issue #367 — a section break under review, in Word's shape (our own
/// XML): paragraph 0's mark carries the first section's `<w:sectPr>`
/// (a small 5.5 × 4 in page, a default header `rIdH1` "Header A", a
/// first-page header `rIdH2` "Header A first" with `<w:titlePg/>`) and
/// is a tracked DELETION (`<w:pPr><w:rPr><w:del/>`). The final section
/// (A4) owns no header reference: it inherits both (absence =
/// link-to-previous). Accepting the deletion makes paragraph 0 part of
/// the final section; its empty header slots take `rIdH1` / `rIdH2`.
/// With `inserted`, the mark is a tracked INSERTION instead (a tracked
/// section break: rejecting removes it). Source of `tools/roundtrip`'s
/// `section_break_revision.docx` (step 54).
pub fn section_break_revision_docx(inserted: bool) -> Vec<u8> {
    let ns = ns_decls();
    let [t0, t1, t2] = SECTION_BREAK_TEXTS;
    let tag = if inserted { "w:ins" } else { "w:del" };
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document {ns}><w:body>\
         <w:p w:rsidR=\"00A1B2C3\"><w:pPr><w:rPr><{tag} w:id=\"1\" w:author=\"Author\" \
         w:date=\"2026-01-02T00:00:00Z\"/></w:rPr><w:sectPr w:rsidR=\"00A1B2C3\">\
         <w:headerReference w:type=\"default\" r:id=\"rIdH1\"/>\
         <w:headerReference w:type=\"first\" r:id=\"rIdH2\"/>\
         <w:pgSz w:w=\"7920\" w:h=\"5760\"/>\
         <w:pgMar w:top=\"720\" w:right=\"720\" w:bottom=\"720\" w:left=\"720\" \
         w:header=\"360\" w:footer=\"360\" w:gutter=\"0\"/><w:titlePg/></w:sectPr></w:pPr>\
         <w:r><w:t>{t0}</w:t></w:r></w:p>\
         <w:p><w:r><w:t>{t1}</w:t></w:r></w:p>\
         <w:p><w:r><w:t>{t2}</w:t></w:r></w:p>\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>\
         </w:body></w:document>"
    );
    let header = |text: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <w:hdr {ns}><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:hdr>"
        )
    };
    let (h1, h2) = (header("Header A"), header("Header A first"));
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
<Override PartName=\"/word/header2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[
        ("rIdH1", HEADER_REL, "header1.xml"),
        ("rIdH2", HEADER_REL, "header2.xml"),
    ]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/header1.xml", h1.as_bytes()),
        ("word/header2.xml", h2.as_bytes()),
    ])
}

/// Issue #365 — the cell texts of [`tracked_table_rows_docx`], row by row.
pub const TRACKED_ROWS_CELLS: [[&str; 2]; 3] = [
    ["kept A", "kept B"],
    ["gone A", "gone B"],
    ["new A", "new B"],
];

/// Issue #365 — a table under review, in Word's shape (no corpus document
/// with a tracked row was at hand; this is our own XML): row 0 untouched
/// but carrying a `<w:trPrChange>` (and the table a `<w:tblPrChange>`, issue
/// #660); row 1 a
/// tracked row DELETION (`<w:trPr><w:del/>`, its cells' text in `<w:del>`
/// runs and their marks deleted); row 2 a tracked row INSERTION
/// (`<w:trPr><w:ins/>`, inserted text and marks). Source of
/// `tools/roundtrip`'s `tracked_table_rows.docx` (step 53).
pub fn tracked_table_rows_docx() -> Vec<u8> {
    const D1: &str = "w:author=\"Author\" w:date=\"2026-01-01T00:00:00Z\"";
    const D2: &str = "w:author=\"Author\" w:date=\"2026-01-02T00:00:00Z\"";
    const D3: &str = "w:author=\"Author\" w:date=\"2026-01-03T00:00:00Z\"";
    let cell = |inner: &str| {
        format!("<w:tc><w:tcPr><w:tcW w:w=\"4675\" w:type=\"dxa\"/></w:tcPr>{inner}</w:tc>")
    };
    let [[k0, k1], [g0, g1], [n0, n1]] = TRACKED_ROWS_CELLS;
    let kept = |t: &str| cell(&format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>"));
    let gone = |t: &str, mark: u32| {
        cell(&format!(
            "<w:p><w:pPr><w:rPr><w:del w:id=\"{mark}\" {D2}/></w:rPr></w:pPr>\
             <w:del w:id=\"{}\" {D2}><w:r><w:delText>{t}</w:delText></w:r></w:del></w:p>",
            mark + 1
        ))
    };
    let new = |t: &str, mark: u32| {
        cell(&format!(
            "<w:p><w:pPr><w:rPr><w:ins w:id=\"{mark}\" {D3}/></w:rPr></w:pPr>\
             <w:ins w:id=\"{}\" {D3}><w:r><w:t>{t}</w:t></w:r></w:ins></w:p>",
            mark + 1
        ))
    };
    let body = format!(
        "<w:p w:rsidR=\"00D0A1B2\"><w:r><w:t>Rows under review</w:t></w:r></w:p>\
         <w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/>\
         <w:tblLook w:val=\"04A0\"/><w:tblPrChange w:id=\"1\" {D1}><w:tblPr>\
         <w:tblW w:w=\"5000\" w:type=\"pct\"/></w:tblPr></w:tblPrChange></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"4675\"/><w:gridCol w:w=\"4675\"/></w:tblGrid>\
         <w:tr w:rsidR=\"00D0A1B2\" w:rsidTr=\"00E3F4A5\"><w:trPr><w:trHeight w:val=\"400\"/>\
         <w:trPrChange w:id=\"2\" {D1}><w:trPr/></w:trPrChange></w:trPr>{}{}</w:tr>\
         <w:tr w:rsidR=\"00D0A1B2\" w:rsidTr=\"00E3F4A5\"><w:trPr><w:del w:id=\"3\" {D2}/></w:trPr>{}{}</w:tr>\
         <w:tr w:rsidR=\"00F6A7B8\"><w:trPr><w:ins w:id=\"8\" {D3}/></w:trPr>{}{}</w:tr>\
         </w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>",
        kept(k0),
        kept(k1),
        gone(g0, 4),
        gone(g1, 6),
        new(n0, 9),
        new(n1, 11),
    );
    docx_with_body(&body)
}

/* ------------------------------------------------------------------ */
/* Issue #345 — encrypted packages + document protection               */
/* ------------------------------------------------------------------ */

/// Issue #345 — an OLE compound file shaped like an MS-OFFCRYPTO encrypted
/// package: the root storage holds an agile `EncryptionInfo` header (version
/// 4.4, a stub descriptor) and an `EncryptedPackage` stream of zeros. It is
/// NOT decryptable — it exercises the detection path
/// (`Event::Error { kind: EncryptedDocument }`), e.g. as
/// `ts/e2e/fixtures/encrypted_stub.docx`.
pub fn encrypted_package_stub() -> Vec<u8> {
    let mut info = vec![0x04, 0x00, 0x04, 0x00, 0x40, 0x00, 0x00, 0x00];
    info.extend_from_slice(
        b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
<encryption xmlns=\"http://schemas.microsoft.com/office/2006/encryption\"/>",
    );
    let mut package = 4096u64.to_le_bytes().to_vec();
    package.resize(8 + 4096, 0);
    crate::opc::cfb::test_writer::build(&[
        ("EncryptionInfo", &info),
        ("EncryptedPackage", &package),
    ])
}

/// Issue #345 — a package whose `<w:body>` holds `body` (plus an A4
/// `<w:sectPr>`) and whose `word/settings.xml` carries
/// `protection_element` (e.g. `<w:documentProtection w:edit="forms"
/// w:enforcement="1"/>`; empty for none), related and declared like Word
/// writes it.
pub fn protected_docx(body: &str, protection_element: &str) -> Vec<u8> {
    let ns = ns_decls();
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document {ns}><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>\
         </w:body></w:document>"
    );
    let settings = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:settings xmlns:w=\"{W_NS}\"><w:zoom w:percent=\"100\"/>{protection_element}\
         <w:defaultTabStop w:val=\"720\"/><w:characterSpacingControl w:val=\"doNotCompress\"/>\
         </w:settings>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[("rId1", SETTINGS_REL, "settings.xml")]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/settings.xml", settings.as_bytes()),
    ])
}

/// Issue #345 — paragraph texts of [`forms_protected_docx`], in body order.
pub const FORMS_FIXTURE_TEXTS: [&str; 5] = [
    "Please fill in the form below.",
    "Name: Your name here.",
    "City: \u{2002}\u{2002}\u{2002}\u{2002}\u{2002}",
    "Notes go here.",
    "Signature (office use only).",
];

/// Issue #345 — a forms-protected document (`<w:documentProtection
/// w:edit="forms" w:enforcement="1"/>`) in Word's own shape:
///
/// 0. protected text;
/// 1. `Name: ` + a run-level plain-text content control holding
///    `Your name here` + `.`;
/// 2. `City: ` + a legacy text form field (`FORMTEXT` with `<w:ffData>`,
///    result = Word's five-EN-SPACE placeholder);
/// 3. a block-level rich-text content control around one paragraph;
/// 4. protected text.
///
/// The `ts/e2e/fixtures/forms_protected.docx` e2e fixture and the
/// engine-wasm enforcement tests both read it.
pub fn forms_protected_docx() -> Vec<u8> {
    let en = "\u{2002}\u{2002}\u{2002}\u{2002}\u{2002}";
    let body = format!(
        "<w:p><w:r><w:t>{p0}</w:t></w:r></w:p>\
         <w:p><w:r><w:t xml:space=\"preserve\">Name: </w:t></w:r>\
         <w:sdt><w:sdtPr><w:alias w:val=\"Name\"/><w:id w:val=\"101\"/><w:text/></w:sdtPr>\
         <w:sdtContent><w:r><w:t>Your name here</w:t></w:r></w:sdtContent></w:sdt>\
         <w:r><w:t>.</w:t></w:r></w:p>\
         <w:p><w:r><w:t xml:space=\"preserve\">City: </w:t></w:r>\
         <w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData><w:name w:val=\"City\"/>\
         <w:enabled/><w:calcOnExit w:val=\"0\"/><w:textInput/></w:ffData></w:fldChar></w:r>\
         <w:r><w:instrText xml:space=\"preserve\"> FORMTEXT </w:instrText></w:r>\
         <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
         <w:r><w:t>{en}</w:t></w:r>\
         <w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>\
         <w:sdt><w:sdtPr><w:alias w:val=\"Notes\"/><w:id w:val=\"102\"/></w:sdtPr>\
         <w:sdtContent><w:p><w:r><w:t>{p3}</w:t></w:r></w:p></w:sdtContent></w:sdt>\
         <w:p><w:r><w:t>{p4}</w:t></w:r></w:p>",
        p0 = FORMS_FIXTURE_TEXTS[0],
        p3 = FORMS_FIXTURE_TEXTS[3],
        p4 = FORMS_FIXTURE_TEXTS[4],
    );
    protected_docx(
        &body,
        "<w:documentProtection w:edit=\"forms\" w:enforcement=\"1\"/>",
    )
}

/// Issue #449 — paragraph texts of [`protected_text_docx`], in body order.
pub const PROTECTED_TEXT_FIXTURE_TEXTS: [&str; 3] = [
    "This document is protected.",
    "Its protection is enforced by the editor: the toolbar shows what it refuses.",
    "Third paragraph, so a selection can span a boundary.",
];

/// Issue #449 — a three-paragraph document whose `<w:documentProtection>`
/// enforces `edit` (`readOnly`, `comments`, `trackedChanges` or `forms`).
/// The shelf must disable every control the mode refuses
/// (`ts/e2e/protection-controls.spec.ts`); the e2e fixtures
/// `readonly_protected.docx`, `comments_protected.docx` and
/// `tracked_protected.docx` are these bytes.
pub fn protected_text_docx(edit: &str) -> Vec<u8> {
    let body: String = PROTECTED_TEXT_FIXTURE_TEXTS
        .iter()
        .map(|t| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>"))
        .collect();
    protected_docx(
        &body,
        &format!("<w:documentProtection w:edit=\"{edit}\" w:enforcement=\"1\"/>"),
    )
}

/// Issue #345 — the text of [`encrypted_agile_docx`]'s one paragraph.
pub const ENCRYPTED_FIXTURE_TEXT: &str = "Top secret: the password is pass.";

/// Issue #345 — a REAL agile-encrypted package (password `pass`, AES-256,
/// SHA-512, Office's 100 000 spins) around a one-paragraph document,
/// produced by the test-only encryptor
/// (`opc::offcrypto::test_encrypt::encrypt_agile`, fixed salts — the bytes
/// are deterministic). `ts/e2e/fixtures/encrypted_agile.docx`.
pub fn encrypted_agile_docx() -> Vec<u8> {
    let plain = docx_with_body(&format!(
        "<w:p><w:r><w:t>{ENCRYPTED_FIXTURE_TEXT}</w:t></w:r></w:p>"
    ));
    crate::opc::offcrypto::test_encrypt::encrypt_agile(
        &plain,
        "pass",
        crate::opc::offcrypto::HashAlg::Sha512,
        100_000,
    )
}

/* ============================== issue #384 — regeneration classes ==== */

/// `proofErr` at both ends of a link (inside it), and around a field's
/// result (inside the field).
pub const REGEN_PROOF_ERR: &str = concat!(
    r#"<w:p w:rsidR="00A1"><w:r><w:t xml:space="preserve">see </w:t></w:r>"#,
    r#"<w:hyperlink w:anchor="target" w:history="1"><w:proofErr w:type="spellStart"/>"#,
    r#"<w:r><w:t>Tilaka</w:t></w:r><w:proofErr w:type="spellEnd"/></w:hyperlink>"#,
    r#"<w:r><w:t xml:space="preserve"> by </w:t></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
    r#"<w:r><w:instrText xml:space="preserve"> DOCPROPERTY  Author  \* MERGEFORMAT </w:instrText></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:proofErr w:type="spellStart"/>"#,
    r#"<w:r w:rsidR="00B2"><w:t>jharrop</w:t></w:r><w:proofErr w:type="spellEnd"/>"#,
    r#"<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
);

/// A pretty-printed tracked insertion: whitespace before and after its
/// start and end tags.
pub const REGEN_PRETTY_INS: &str = "<w:p w:rsidR=\"00A2\">\n      <w:pPr>\n        <w:jc w:val=\"center\"/>\n      </w:pPr>\n      <w:ins w:id=\"2\" w:author=\"jharrop\" w:date=\"2012-06-27T21:14:00Z\">\n        <w:r>\n          <w:t xml:space=\"preserve\">This contains </w:t>\n        </w:r>\n        <w:proofErr w:type=\"spellStart\"/>\n        <w:r>\n          <w:t>etc</w:t>\n        </w:r>\n        <w:proofErr w:type=\"spellEnd\"/>\n      </w:ins>\n    </w:p>";

/// A heading whose `_Toc*` bookmark covers only part of its text, in a
/// pretty-printed part.
pub const REGEN_TOC_HEADING: &str = "<w:p w:rsidR=\"00A3\">\n      <w:pPr>\n        <w:jc w:val=\"left\"/>\n      </w:pPr>\n      <w:bookmarkStart w:id=\"2\" w:name=\"_Toc467580795\"/>\n      <w:r w:rsidRPr=\"00C33400\">\n        <w:t>Article 1</w:t>\n      </w:r>\n      <w:bookmarkEnd w:id=\"2\"/>\n      <w:r w:rsidRPr=\"00C33400\">\n        <w:t xml:space=\"preserve\"> </w:t>\n      </w:r>\n    </w:p>";

/// An in-paragraph smart tag (with its property child) and custom-XML
/// wrapper.
pub const REGEN_WRAPPERS: &str = concat!(
    r#"<w:p w:rsidR="00A4"><w:r><w:t xml:space="preserve">in </w:t></w:r>"#,
    r#"<w:smartTag w:uri="urn:schemas-microsoft-com:office:smarttags" w:element="place">"#,
    r#"<w:smartTagPr><w:attr w:name="country-region" w:val="RU"/></w:smartTagPr>"#,
    r#"<w:r><w:t>Moscow</w:t></w:r></w:smartTag>"#,
    r#"<w:r><w:t xml:space="preserve"> and </w:t></w:r>"#,
    r#"<w:customXml w:uri="urn:x" w:element="city"><w:r><w:t>Kyiv</w:t></w:r></w:customXml>"#,
    r#"</w:p>"#,
);

/// A hyperlink field inside a tracked deletion (`<w:delInstrText>`).
pub const REGEN_DELETED_FIELD: &str = concat!(
    r#"<w:p w:rsidR="00A5"><w:r><w:t xml:space="preserve">kept </w:t></w:r>"#,
    r#"<w:del w:id="4" w:author="pavel" w:date="2009-07-24T15:05:00Z">"#,
    r#"<w:r w:rsidDel="00950B03"><w:fldChar w:fldCharType="begin"/></w:r>"#,
    r#"<w:r w:rsidDel="00950B03"><w:delInstrText xml:space="preserve"> HYPERLINK "http://example.com/" </w:delInstrText></w:r>"#,
    r#"<w:r w:rsidDel="00950B03"><w:fldChar w:fldCharType="separate"/></w:r>"#,
    r#"<w:r w:rsidDel="00950B03"><w:delText>gone</w:delText></w:r>"#,
    r#"<w:r w:rsidDel="00950B03"><w:fldChar w:fldCharType="end"/></w:r>"#,
    r#"</w:del></w:p>"#,
);

/// Whitespace between a run's children (after a leading
/// `<w:lastRenderedPageBreak/>`, after a `<w:br/>`), an empty `<w:pict/>`
/// run and an empty paragraph.
pub const REGEN_RUN_CHILDREN: &str = concat!(
    "<w:p w:rsidR=\"00A6\">\n  <w:r>\n    <w:lastRenderedPageBreak/>\n    <w:t>after break</w:t>\n  </w:r>\n",
    "  <w:r>\n    <w:br/>\n    <w:t xml:space=\"preserve\">line two</w:t>\n  </w:r>\n</w:p>",
    r#"<w:p w:rsidR="00A7"><w:r><w:t>pict</w:t></w:r><w:r><w:rPr><w:sz w:val="26"/></w:rPr><w:lastRenderedPageBreak/><w:pict/></w:r></w:p>"#,
    r#"<w:p w:rsidR="00A8" w:rsidRDefault="00A8"/>"#,
);

/// A TOC across two paragraphs: the untrimmed instruction and run
/// properties of its prologue, its end run in the last paragraph.
pub const REGEN_TOC_FIELD: &str = concat!(
    r#"<w:p w:rsidR="00A9"><w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType="begin"/></w:r>"#,
    r#"<w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
    r#"<w:hyperlink w:anchor="_Toc467580795" w:history="1"><w:r><w:t>Article 1</w:t></w:r></w:hyperlink></w:p>"#,
    r#"<w:p w:rsidR="00AA"><w:r><w:rPr><w:b/><w:bCs/><w:noProof/></w:rPr><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
);

/// Issue #384 — every regeneration class, one paragraph (or two) each:
/// [`REGEN_PROOF_ERR`], [`REGEN_PRETTY_INS`], [`REGEN_TOC_HEADING`],
/// [`REGEN_WRAPPERS`], [`REGEN_DELETED_FIELD`], [`REGEN_RUN_CHILDREN`]
/// (three paragraphs), [`REGEN_TOC_FIELD`] (two) — ten paragraphs.
pub fn regen_classes_body() -> String {
    [
        REGEN_PROOF_ERR,
        REGEN_PRETTY_INS,
        REGEN_TOC_HEADING,
        REGEN_WRAPPERS,
        REGEN_DELETED_FIELD,
        REGEN_RUN_CHILDREN,
        REGEN_TOC_FIELD,
    ]
    .concat()
}

/// Issue #384 — [`regen_classes_body`] in a minimal package.
pub fn regen_classes_docx() -> Vec<u8> {
    docx_with_body(&regen_classes_body())
}

/* ============================ issue #419 — per-child pPr reuse ==== */

/// Issue #419 — a paragraph whose `<w:pPr>` carries what the model used
/// to lose when ONE property changed: leader tabs, border edges with
/// `w:space` / `w:shadow` / a theme colour, a `pct25` pattern shading,
/// autospacing, the physical `w:left` indent spelling and `jc="right"`.
pub const PPR_ATTRS_PARAGRAPH: &str = concat!(
    r#"<w:p w:rsidR="00B1"><w:pPr><w:pBdr>"#,
    r#"<w:top w:val="single" w:sz="4" w:space="1" w:color="auto" w:shadow="1"/>"#,
    r#"<w:left w:val="double" w:sz="6" w:space="4" w:color="FF0000" w:themeColor="accent2"/>"#,
    r#"<w:bottom w:val="single" w:sz="4" w:space="1" w:color="auto"/>"#,
    r#"</w:pBdr><w:shd w:val="pct25" w:color="FF0000" w:fill="00FF00"/>"#,
    r#"<w:tabs><w:tab w:val="left" w:leader="hyphen" w:pos="2880"/><w:tab w:val="right" w:leader="dot" w:pos="9350"/></w:tabs>"#,
    r#"<w:spacing w:before="100" w:beforeAutospacing="1" w:after="100" w:afterAutospacing="1"/>"#,
    r#"<w:ind w:left="720" w:firstLine="360"/><w:jc w:val="right"/></w:pPr>"#,
    r#"<w:r><w:t>Bordered, shaded, tabbed</w:t></w:r></w:p>"#,
);

/// Issue #419 — a section-mark paragraph (the `<w:sectPr>` inside its
/// `<w:pPr>`); docDefaults give it spacing it does not spell.
pub const PPR_SECTION_PARAGRAPH: &str = concat!(
    r#"<w:p w:rsidR="00B2"><w:pPr><w:jc w:val="center"/><w:sectPr w:rsidR="00B2">"#,
    r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>"#,
    r#"<w:cols w:space="708"/></w:sectPr></w:pPr><w:r><w:t>End of section one</w:t></w:r></w:p>"#,
);

/// Issue #419 — a paragraph with no `<w:pPr>` at all.
pub const PPR_PLAIN_PARAGRAPH: &str =
    r#"<w:p w:rsidR="00B3"><w:r><w:t>Plain body text</w:t></w:r></w:p>"#;

/// Issue #419 — the three paragraphs above over a styles part whose
/// docDefaults give every paragraph `after="200"` / `line="276"`.
pub fn ppr_attributes_docx() -> Vec<u8> {
    let body = [
        PPR_ATTRS_PARAGRAPH,
        PPR_SECTION_PARAGRAPH,
        PPR_PLAIN_PARAGRAPH,
    ]
    .concat();
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>"
    );
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:styles xmlns:w=\"{W_NS}\"><w:docDefaults><w:pPrDefault><w:pPr>\
         <w:spacing w:after=\"200\" w:line=\"276\" w:lineRule=\"auto\"/>\
         </w:pPr></w:pPrDefault></w:docDefaults></w:styles>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml",
    )]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
    ])
}

/* ============================ issue #371 — styles.xml patched ==== */

/// Issue #371 — a Word-shaped `styles.xml`: `<w:docDefaults>` with
/// unmodeled children, `<w:latentStyles>`, paragraph styles carrying
/// `<w:uiPriority>` / `<w:qFormat>` / `<w:rsid>` / `<w:lang>`, a
/// character style (`Hyperlink`), a table style and a numbering style —
/// everything a regenerated part used to drop.
pub const STYLES_PATCH_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14">"#,
    r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorEastAsia" w:hAnsiTheme="minorHAnsi" w:cstheme="minorBidi"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US" w:eastAsia="ja-JP" w:bidi="ar-SA"/></w:rPr></w:rPrDefault>"#,
    r#"<w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#,
    r#"<w:latentStyles w:defLockedState="0" w:defUIPriority="99" w:defSemiHidden="0" w:defUnhideWhenUsed="0" w:defQFormat="0" w:count="376"><w:lsdException w:name="Normal" w:uiPriority="0" w:qFormat="1"/><w:lsdException w:name="heading 1" w:uiPriority="9" w:qFormat="1"/></w:latentStyles>"#,
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/><w:rsid w:val="00A1B2C3"/></w:style>"#,
    r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:link w:val="Heading1Char"/><w:uiPriority w:val="9"/><w:qFormat/><w:rsid w:val="00D4E5F6"/>"#,
    r#"<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="0"/><w:outlineLvl w:val="0"/></w:pPr>"#,
    r#"<w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/><w:color w:val="2F5496" w:themeColor="accent1" w:themeShade="BF"/><w:kern w:val="32"/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style>"#,
    r#"<w:style w:type="character" w:customStyle="1" w:styleId="Heading1Char"><w:name w:val="Heading 1 Char"/><w:basedOn w:val="DefaultParagraphFont"/><w:link w:val="Heading1"/><w:uiPriority w:val="9"/><w:rPr><w:sz w:val="32"/></w:rPr></w:style>"#,
    r#"<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/><w:rPr><w:color w:val="0563C1" w:themeColor="hyperlink"/><w:u w:val="single"/></w:rPr></w:style>"#,
    r#"<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>"#,
    r#"<w:style w:type="numbering" w:default="1" w:styleId="NoList"><w:name w:val="No List"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/></w:style>"#,
    r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="Quote2"><w:name w:val="Zitat &amp; Quelle"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/></w:pPr><w:rPr><w:i/></w:rPr></w:style>"#,
    "</w:styles>",
);

/// Issue #371 — [`STYLES_PATCH_XML`] under a heading, a body paragraph
/// in `Quote2` and a run in the `Hyperlink` character style.
pub fn styles_patch_docx() -> Vec<u8> {
    let body = concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Chapter one</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:pStyle w:val="Quote2"/></w:pPr><w:r><w:t xml:space="preserve">See </w:t></w:r><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>the link</w:t></w:r></w:p>"#,
    );
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml",
    )]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", STYLES_PATCH_XML.as_bytes()),
    ])
}

/* Issues #335 / #357 / #326 — run-content elements and hyphenation. */
#[path = "test_fixtures_run_content.rs"]
mod run_content;
pub use run_content::*;

#[path = "test_fixtures_page_decor.rs"]
mod page_decor;
pub use page_decor::*;

/* Issue #455 — paragraph decorations inside table cells. */
#[path = "test_fixtures_cell_decor.rs"]
mod cell_decor;
pub use cell_decor::*;

/* Issue #556 — the default paragraph style formats unstyled paragraphs. */
#[path = "test_fixtures_default_style.rs"]
mod default_style;
pub use default_style::*;

/* Issue #558 — the default CHARACTER style formats runs naming none. */
#[path = "test_fixtures_default_char_style.rs"]
mod default_char_style;
pub use default_char_style::*;

/* Issue #354 — `settings.xml` trackRevisions / mirrorMargins. */
#[path = "test_fixtures_settings.rs"]
mod settings;
pub use settings::*;

/* Issue #884 — the finer points of tab stops, as Word prints them. */
#[path = "test_fixtures_tab_details.rs"]
mod tab_details;
pub use tab_details::*;

/// Issue #264 — comments in headers, footers, notes and text boxes.
#[path = "test_fixtures_story_comments.rs"]
mod story_comments;
pub use story_comments::*;

/// Issue #1073 — tab stops in the styles.
#[path = "test_fixtures_style_tabs.rs"]
mod style_tabs;
pub use style_tabs::*;

/// Issue #872 — exact top and bottom margins under tall bands.
#[path = "test_fixtures_page_margins.rs"]
mod page_margins;
pub use page_margins::*;

/* Issue #356 — a table formatted by a banded table style. */
#[path = "test_fixtures_table_style.rs"]
mod table_style;
pub use table_style::*;

/* How tables look and measure, in packages whose numbers are easy to read. */
#[path = "test_fixtures_table_look.rs"]
mod table_look;
pub use table_look::*;

/// Issues #1060 / #955 — shading.
#[path = "test_fixtures_shading.rs"]
mod shading;
pub use shading::*;

/// Issue #1061 — turned text, text that may not wrap, text that fills its cell.
#[path = "test_fixtures_cell_text.rs"]
mod cell_text;
pub use cell_text::*;

/// Issue #382 — a paragraph centred by a tracked change whose
/// `<w:pPrChange>` (`w:id="7"`, by Ann) records it right-aligned, then a
/// plain paragraph. No styles part.
pub fn tracked_paragraph_change_docx() -> Vec<u8> {
    docx_with_body(concat!(
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="7" w:author="Ann" w:date="2026-03-01T00:00:00Z"><w:pPr><w:jc w:val="right"/></w:pPr></w:pPrChange></w:pPr><w:r><w:t>changed</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>plain</w:t></w:r></w:p>"#,
    ))
}

/* Issue #460 — uneven text columns, LTR with the line between and RTL. */
#[path = "test_fixtures_columns.rs"]
mod columns;
pub use columns::*;

/* Issues #630 / #451 / #432 — styles that bind lists and draw borders. */
#[path = "test_fixtures_list_style.rs"]
mod list_style;
use list_style::list_package;
pub use list_style::*;
/* Issue #1250 — "List Bullet", "List Bullet 2" …: a list of one level each. */
#[path = "test_fixtures_list_family.rs"]
mod list_family;
pub use list_family::*;

/* Issues #803 / #765 / #746 — lists that count together, rich levels. */
#[path = "test_fixtures_numbering.rs"]
mod numbering;
pub use numbering::*;

/* Issues #885 / #886 / #916 — where a list's number stands, how it looks
and when it is hidden, measured in Word. */
#[path = "test_fixtures_list_numbers.rs"]
mod list_numbers;
pub use list_numbers::*;

/* Issue #887 — lists made with a Word list style. */
#[path = "test_fixtures_list_style_link.rs"]
mod list_style_link;
pub use list_style_link::*;
#[path = "test_fixtures_list_formats.rs"]
mod list_formats;
pub use list_formats::*;

#[path = "test_fixtures_paragraph_spacing.rs"]
mod paragraph_spacing;
pub use paragraph_spacing::*;

/* Issue #191 — cropped, padded, turned and mirrored pictures. */
#[path = "test_fixtures_pictures.rs"]
mod pictures;
pub use pictures::*;

/// Issue #894 — pictures with a link inside their drawing.
#[path = "test_fixtures_linked_pictures.rs"]
mod linked_pictures;
pub use linked_pictures::*;
#[path = "test_fixtures_external_pictures.rs"]
mod external_pictures;
pub use external_pictures::*;

/* Issue #856 — shapes, groups, lines, VML and the horizontal line. */
#[path = "test_fixtures_shapes.rs"]
mod shapes;
pub use shapes::*;

/* Issue #730 — Word's symbol-font bullets, a Symbol run and a `<w:sym>`. */
#[path = "test_fixtures_symbol_fonts.rs"]
mod symbol_fonts;
pub use symbol_fonts::*;

/* Issues #758 / #628 — every list and heading shape the accessibility
mirror describes. */
#[path = "test_fixtures_lists_headings.rs"]
mod lists_headings;
pub use lists_headings::*;

/* Issue #862 — a content control of every kind. */
#[path = "test_fixtures_controls.rs"]
mod controls;
pub use controls::*;
/// Issue #858 — Office Math.
#[path = "test_fixtures_formulas.rs"]
pub mod formulas;

/* Issue #860 — a page colour, a watermark in every kind of header and
Word's horizontal lines. */
#[path = "test_fixtures_page_marks.rs"]
mod page_marks;
pub use page_marks::*;

/* Issue #935 — a gradient, a picture or a texture over the page colour. */
#[path = "test_fixtures_page_fill.rs"]
mod page_fill;
pub use page_fill::*;

/* Issue #859 — charts. */
#[path = "test_fixtures_chart.rs"]
mod chart;
pub use chart::*;
/* Issue #948 — the charts of reports. */
#[path = "test_fixtures_chart_report.rs"]
mod chart_report;
pub use chart_report::*;

/* Issues #928 / #722 — packages with footnotes and endnotes. */
#[path = "test_fixtures_notes.rs"]
mod notes;
pub use notes::*;

/* Issue #1306 — documents that bring their fonts along. */
#[path = "test_fixtures_embedded_fonts.rs"]
mod embedded_fonts;
pub use embedded_fonts::*;

/* Issue #1190 — controls that show a value of a data part. */
#[path = "test_fixtures_bound.rs"]
pub mod bound;

/// Issue #1197 - digitally signed files.
#[path = "test_fixtures_signed.rs"]
mod signed;
pub use signed::{signed_docx, with_signature};

/// Issue #1193 - documents, templates and their macro kinds.
#[path = "test_fixtures_word_files.rs"]
mod word_files;
pub use word_files::{word_file, word_package};
