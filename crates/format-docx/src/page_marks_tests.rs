//! Issue #860 — page colour, text watermarks and horizontal lines through the
//! `.docx` reader and writer: read into the model, byte-identical on a
//! zero-edit save, and spelled the way Word spells them when they are set
//! here.

use crate::reader::read_docx;
use crate::test_fixtures::{
    PAGE_COLOR, WATERMARK_TEXTS, docx_with_body, horizontal_line_run, page_marks_document_xml,
    page_marks_docx,
};
use crate::writer::save_docx;
use engine::horizontal_line::{HorizontalLine, HorizontalLineAlign, HorizontalLineWidth};
use engine::watermark::{WATERMARK_DIAGONAL, Watermark, watermark_anchor, watermark_of};
use engine::{DocumentTree, EMU_PER_PT, InlineKind};

fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut entry = zip.by_name(name).expect("part");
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

fn lines(doc: &DocumentTree) -> Vec<HorizontalLine> {
    doc.blocks
        .iter()
        .filter_map(|b| b.as_paragraph())
        .flat_map(|p| &p.inline_objects)
        .filter_map(|o| match &o.kind {
            InlineKind::HorizontalLine(l) => Some(l.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_fixture_reads_as_word_draws_it() {
    let doc = open(&page_marks_docx());
    assert_eq!(doc.settings.shown_page_color(), Some(PAGE_COLOR));
    let pt = |n: i64| n * EMU_PER_PT;
    use HorizontalLineAlign::*;
    use HorizontalLineWidth::*;
    let line = |width, h: f64, align, color| HorizontalLine {
        width,
        height_emu: (h * EMU_PER_PT as f64) as i64,
        align,
        color,
    };
    assert_eq!(
        lines(&doc),
        [
            line(Full, 1.5, Center, [0xA0; 3]),
            line(PerMille(500), 3.0, Center, [0xC0, 0, 0]),
            line(PerMille(500), 6.0, Right, [0, 0x70, 0xC0]),
            line(Emu(pt(200)), 12.0, Left, [0, 0xB0, 0x50]),
            /* A width without `o:hrpct` is not followed. */
            line(Full, 1.5, Center, [0; 3]),
        ]
    );
    let refs = engine::resolve_hf_inheritance(&doc.effective_sections());
    let of = |rid: &Option<String>| {
        let blocks = &doc.headers[rid.as_deref().expect("a header")];
        let p = blocks[0].as_paragraph().expect("a paragraph");
        assert_eq!(p.inline_objects.len(), 1);
        assert_eq!(
            p.inline_objects[0].anchor.as_deref(),
            Some(&watermark_anchor())
        );
        watermark_of(blocks).expect("a watermark").clone()
    };
    let silver = [0xC0, 0xC0, 0xC0, 128];
    let mark = |text: &str, w, h| Watermark {
        text: text.into(),
        font: "Calibri".into(),
        color: silver,
        width_emu: pt(w),
        height_emu: pt(h),
        rotation: WATERMARK_DIAGONAL,
        ..Watermark::default()
    };
    let h = &refs[1].0;
    assert_eq!(of(&h.default), mark(WATERMARK_TEXTS[0], 400, 160));
    assert_eq!(of(&h.even), mark(WATERMARK_TEXTS[1], 360, 150));
    assert_eq!(
        of(&h.first),
        Watermark {
            bold: true,
            color: [0xC0, 0, 0, 128],
            rotation: 0,
            ..mark(WATERMARK_TEXTS[2], 380, 70)
        }
    );
}

#[test]
fn a_page_colour_shows_only_when_the_settings_say_so() {
    let mut doc = open(&page_marks_docx());
    doc.settings.display_background = false;
    assert_eq!(doc.settings.page_color, Some(PAGE_COLOR));
    assert_eq!(doc.settings.shown_page_color(), None);
}

#[test]
fn a_save_without_an_edit_changes_nothing() {
    let docx = page_marks_docx();
    let out = saved(&open(&docx));
    assert_eq!(part(&out, "word/document.xml"), page_marks_document_xml());
    for name in names(&docx) {
        assert_eq!(part(&out, &name), part(&docx, &name), "{name}");
    }
}

#[test]
fn the_page_colour_changes_two_elements() {
    let docx = page_marks_docx();
    let doc = open(&docx);
    let blue = doc
        .try_set_page_color(Some([0xDD, 0xEB, 0xF7]), None)
        .expect("a change");
    assert!(
        blue.try_set_page_color(Some([0xDD, 0xEB, 0xF7]), None)
            .is_none()
    );
    let out = saved(&blue);
    assert_eq!(
        part(&out, "word/document.xml"),
        page_marks_document_xml().replace("FFF2CC", "DDEBF7")
    );
    assert_eq!(
        part(&out, "word/settings.xml"),
        part(&docx, "word/settings.xml")
    );
    let none = blue.try_set_page_color(None, None).expect("a change");
    let out = saved(&none);
    assert_eq!(
        part(&out, "word/document.xml"),
        page_marks_document_xml().replace("<w:background w:color=\"FFF2CC\"/>", "")
    );
    assert_eq!(open(&out).settings.shown_page_color(), None);

    /* A document that had neither. */
    let plain = open(&docx_with_body("<w:p><w:r><w:t>Text</w:t></w:r></w:p>"));
    let colored = plain
        .try_set_page_color(Some([1, 2, 0xAB]), None)
        .expect("change");
    let out = saved(&colored);
    let xml = part(&out, "word/document.xml");
    assert!(
        xml.contains("<w:background w:color=\"0102AB\"/><w:body>"),
        "{xml}"
    );
    assert!(part(&out, "word/settings.xml").contains("<w:displayBackgroundShape/>"));
    assert_eq!(open(&out).settings.shown_page_color(), Some([1, 2, 0xAB]));
}

/// `xml` without the elements that name the headers of a section.
fn without_header_references(xml: &str) -> String {
    let mut pieces = xml.split("<w:headerReference ");
    let mut out = pieces.next().unwrap_or_default().to_string();
    for piece in pieces {
        out.push_str(piece.split_once("/>").map_or("", |(_, rest)| rest));
    }
    out
}

#[test]
fn a_new_watermark_is_the_shape_word_writes() {
    let docx = page_marks_docx();
    let doc = open(&docx);
    let mark = Watermark {
        text: "سري & \"خاص\"".into(),
        font: "Amiri".into(),
        italic: true,
        color: [0x12, 0x34, 0x56, 255],
        ..Watermark::default()
    };
    let doc = doc.try_set_watermark(Some(&mark)).expect("a change");
    let out = saved(&doc);
    /* The first section had no header for a first page: it gets one, and
    nothing else of the body changes. */
    let xml = part(&out, "word/document.xml");
    assert_eq!(xml.matches("w:type=\"first\"").count(), 2, "{xml}");
    assert_eq!(
        without_header_references(&xml),
        without_header_references(&page_marks_document_xml())
    );
    let back = open(&out);
    let refs = engine::resolve_hf_inheritance(&back.effective_sections());
    let h = &refs[1].0;
    let mut ids = Vec::new();
    for (rid, text) in [
        (&h.default, "The default header"),
        (&h.even, "The even header"),
        (&h.first, "The first header"),
    ] {
        let blocks = &back.headers[rid.as_deref().expect("header")];
        let p = blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(p.text, format!("\u{FFFC}{text}"));
        assert_eq!(
            p.inline_objects[0].anchor.as_deref(),
            Some(&watermark_anchor())
        );
        let read = watermark_of(blocks).expect("the watermark");
        assert!(read.width_emu > 0 && read.height_emu > 0);
        assert_eq!(
            read,
            &Watermark {
                width_emu: read.width_emu,
                height_emu: read.height_emu,
                ..mark.clone()
            }
        );
    }
    for name in ["word/header1.xml", "word/header2.xml", "word/header3.xml"] {
        let xml = part(&out, name);
        assert_eq!(xml.matches("<v:shape ").count(), 1, "{xml}");
        let at = xml.find("PowerPlusWaterMarkObject").expect("Word's name");
        ids.push(xml[at..].split('"').next().unwrap_or("").to_string());
    }
    ids.dedup();
    assert_eq!(ids.len(), 3, "shape ids are apart");
    /* One header, and the part that defines its style (#1069): this package
    has no `styles.xml`. The text of the body looks as before. */
    let source = names(&docx);
    let mut added = names(&out);
    added.retain(|n| !source.contains(n));
    assert_eq!(added, ["word/header4.xml", "word/styles.xml"]);
    assert!(part(&out, "word/header4.xml").contains("<w:pStyle w:val=\"Header\"/>"));
    assert!(part(&out, "word/styles.xml").contains("w:styleId=\"Header\""));
    assert_eq!(back.style_defaults, doc.style_defaults);
    assert_eq!(back.style_run_defaults, doc.style_run_defaults);
    let looks = |d: &DocumentTree| -> Vec<_> {
        let paragraphs = d.blocks.iter().filter_map(|b| b.as_paragraph());
        paragraphs.map(|p| p.props.clone()).collect()
    };
    assert_eq!(looks(&back), looks(&doc));

    /* And away again: the text of the headers stays. */
    let gone = back.try_set_watermark(None).expect("a change");
    assert!(gone.watermark().is_none());
    assert!(gone.try_set_watermark(None).is_none());
    let out = saved(&gone);
    let xml = part(&out, "word/header1.xml");
    assert!(
        xml.contains("The default header") && !xml.contains("v:shape"),
        "{xml}"
    );
}

#[test]
fn a_document_without_headers_gets_one_for_its_watermark() {
    let doc = open(&docx_with_body("<w:p><w:r><w:t>Text</w:t></w:r></w:p>"));
    let mark = Watermark {
        text: "DRAFT".into(),
        ..Watermark::default()
    };
    let out = saved(&doc.try_set_watermark(Some(&mark)).expect("a change"));
    let back = open(&out);
    assert_eq!(back.watermark().map(|w| w.text.as_str()), Some("DRAFT"));
    /* One of each kind, as Word writes them: a first page made different
    later has its watermark too. */
    assert_eq!(back.headers.len(), 3);
    for blocks in back.headers.values() {
        assert_eq!(watermark_of(blocks).map(|w| w.text.as_str()), Some("DRAFT"));
    }
    let mut first = back.clone();
    first.body_section.title_pg = true;
    let refs = engine::resolve_hf_inheritance(&first.effective_sections());
    assert!(refs[0].0.first.is_some() && refs[0].0.even.is_some());
}

#[test]
fn a_new_line_is_the_shape_word_writes() {
    let body = format!(
        "<w:p>{}</w:p>",
        horizontal_line_run("style=\"width:0;height:1.5pt\" o:hr=\"t\"", 1025)
    )
    .replace(
        "<w:pict>",
        "<w:pict xmlns:v=\"urn:schemas-microsoft-com:vml\" \
xmlns:o=\"urn:schemas-microsoft-com:office:office\">",
    );
    let mut doc = open(&docx_with_body(&body));
    for line in [
        HorizontalLine::default(),
        HorizontalLine {
            width: HorizontalLineWidth::PerMille(250),
            align: HorizontalLineAlign::Right,
            ..HorizontalLine::default()
        },
        HorizontalLine {
            width: HorizontalLineWidth::Emu(100 * EMU_PER_PT),
            height_emu: 6 * EMU_PER_PT,
            align: HorizontalLineAlign::Left,
            color: [1, 2, 3],
        },
    ] {
        let p = doc.blocks[0].as_paragraph_mut().expect("paragraph");
        p.inline_objects[0].kind = InlineKind::HorizontalLine(line.clone());
        p.dirty = true;
        assert_eq!(lines(&open(&saved(&doc))), [line]);
    }
}

/// Issue #934 — a picture watermark reads as a floating picture of the
/// header, pale and where its style puts it; its bytes stay, also when the
/// header's text is edited, and a new size is written without losing the
/// place or the paling.
#[test]
fn a_picture_watermark_is_a_pale_float_of_the_header() {
    let docx = crate::test_fixtures::picture_watermark_docx(b"not decoded here");
    let doc = open(&docx);
    let picture = |d: &DocumentTree| {
        let blocks = d.headers.values().next().expect("a header");
        let p = blocks[0].as_paragraph().expect("a paragraph");
        assert_eq!(p.inline_objects.len(), 1);
        p.inline_objects[0].clone()
    };
    let o = picture(&doc);
    let InlineKind::Image {
        width_emu,
        height_emu,
        framing,
        ..
    } = &o.kind
    else {
        panic!("a picture: {o:?}");
    };
    assert_eq!(
        (*width_emu, *height_emu),
        (200 * EMU_PER_PT, 100 * EMU_PER_PT)
    );
    assert!(framing.washout);
    assert_eq!(o.anchor.as_deref(), Some(&watermark_anchor()));

    let again = saved(&doc);
    assert_eq!(
        part(&again, "word/header1.xml"),
        part(&docx, "word/header1.xml")
    );

    let rid = doc.headers.keys().next().expect("a header").clone();
    let mut blocks = doc.headers[&rid].clone();
    let engine::Block::Paragraph(p) = &mut blocks[0] else {
        panic!("a paragraph");
    };
    if let InlineKind::Image { width_emu, .. } = &mut p.inline_objects[0].kind {
        *width_emu = 150 * EMU_PER_PT;
    }
    p.dirty = true;
    let sized = doc.with_updated_header_part(&rid, blocks);
    let back = picture(&open(&saved(&sized)));
    let InlineKind::Image {
        width_emu, framing, ..
    } = &back.kind
    else {
        panic!("a picture: {back:?}");
    };
    assert_eq!(*width_emu, 150 * EMU_PER_PT);
    assert!(framing.washout);
    let a = back.anchor.expect("still floating");
    assert!(a.behind_doc);
}

/// A letterhead of Word 97 to 2007 covers the page from its corner: its
/// offsets from the text are negative.
#[test]
fn an_old_letterhead_starts_in_the_page_corner() {
    let anchor = crate::parts::page_vml::picture_anchor(
        "position:absolute;margin-left:-72pt;margin-top:-.5in;width:595pt;height:842pt;\
         z-index:-251658240",
    );
    let at = |offset: &engine::FloatOffset| match offset {
        engine::FloatOffset::Emu(v) => *v,
        other => panic!("{other:?}"),
    };
    assert_eq!(at(&anchor.position_h.offset), -72 * EMU_PER_PT);
    assert_eq!(at(&anchor.position_v.offset), -36 * EMU_PER_PT);
    assert!(anchor.behind_doc);
}

/// `docx` with its first header rewritten.
fn with_header(docx: &[u8], edit: impl Fn(&str) -> String) -> Vec<u8> {
    let parts: Vec<(String, String)> = names(docx)
        .into_iter()
        .map(|name| {
            let text = part(docx, &name);
            let text = match name.as_str() {
                "word/header1.xml" => edit(&text),
                _ => text,
            };
            (name, text)
        })
        .collect();
    let entries = parts.iter().map(|(n, t)| (n.as_str(), t.as_bytes()));
    crate::test_fixtures::zip_entries(entries.collect())
}

/// A letterhead set in WordArt is no watermark: choosing and removing one
/// leaves it, byte for byte.
#[test]
fn a_header_keeps_its_word_art() {
    let art = "<w:pict><v:shape id=\"WordArt 5\" type=\"#_x0000_t136\" \
style=\"position:absolute;margin-left:0;margin-top:0;width:200pt;height:30pt;z-index:1\" \
fillcolor=\"#1f4e79\"><v:textpath style=\"font-family:&quot;Calibri&quot;\" \
string=\"ACME GmbH\"/></v:shape></w:pict>";
    let docx = with_header(
        &crate::test_fixtures::picture_watermark_docx(b"not decoded here"),
        |xml| {
            let start = xml.find("<w:pict>").expect("a pict");
            let end = xml.find("</w:pict>").expect("its end") + "</w:pict>".len();
            format!("{}{art}{}", &xml[..start], &xml[end..])
        },
    );
    let doc = open(&docx);
    assert_eq!(doc.shown_watermark(), None);
    assert!(doc.try_set_watermark(None).is_none(), "nothing to remove");
    let mark = Watermark {
        text: "DRAFT".into(),
        ..Watermark::default()
    };
    let marked = open(&saved(
        &doc.try_set_watermark(Some(&mark)).expect("a change"),
    ));
    assert_eq!(marked.watermark().map(|w| w.text.as_str()), Some("DRAFT"));
    let with = part(&saved(&marked), "word/header1.xml");
    assert!(
        with.contains(art) && with.contains("string=\"DRAFT\""),
        "{with}"
    );
    let gone = saved(&marked.try_set_watermark(None).expect("a change"));
    let without = part(&gone, "word/header1.xml");
    assert!(
        without.contains(art) && !without.contains("DRAFT"),
        "{without}"
    );
}

/// The headers a watermark needs leave the rest of the section alone, also
/// what the editor does not model: a cover page stays centred.
#[test]
fn a_section_keeps_its_settings_when_it_gets_a_header() {
    let settings = "<w:pgSz w:w=\"12240\" w:h=\"15840\" w:code=\"1\"/><w:pgMar w:top=\"1440\" \
w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" \
w:gutter=\"0\"/><w:vAlign w:val=\"center\"/><w:docGrid w:linePitch=\"360\"/></w:sectPr>";
    let docx = docx_with_body(&format!(
        "<w:p><w:r><w:t>Text</w:t></w:r></w:p><w:sectPr w:rsidR=\"00A1\">{settings}"
    ));
    let mark = Watermark {
        text: "DRAFT".into(),
        ..Watermark::default()
    };
    let doc = open(&docx)
        .try_set_watermark(Some(&mark))
        .expect("a change");
    let xml = part(&saved(&doc), "word/document.xml");
    let section = &xml[xml.find("<w:sectPr").expect("a section")..];
    assert!(
        section.starts_with("<w:sectPr w:rsidR=\"00A1\"><w:headerReference "),
        "{section}"
    );
    assert!(section.contains(&format!("/>{settings}")), "{section}");
    assert_eq!(open(&saved(&doc)).headers.len(), 3);
}
