//! Issue #1271 — the five ways to justify, through the engine: the lines of
//! every place that holds text, what the dialog reads and sets, the caret in a
//! drawn-out letter, a copy, review mode, and the width of a table's column.

use super::*;
use crate::font_substitution_tests::engine_with_editor_faces;
use crate::review_record_tests::{caret, check, done, open, save};
use crate::story_tab_tests::apply;
use bridge::{
    Alignment as Side, HeaderFooterArea, ParagraphPropertiesPatch as Patch, ParagraphValues,
};
use format_docx::test_fixtures::{
    SHAPES_DOCUMENT_XML, docx_of, docx_with_styles, note_reference, note_separators,
};

/// Every way, its word in the file, and whether it draws letters out.
const WAYS: [(Side, &str, bool); 5] = [
    (Side::Justify, "both", false),
    (Side::Distribute, "distribute", false),
    (Side::LowKashida, "lowKashida", true),
    (Side::MediumKashida, "mediumKashida", true),
    (Side::HighKashida, "highKashida", true),
];

const ARABIC: &str = "تلتزم الشركة بتنفيذ جميع الأعمال المتفق عليها وفق الجدول الزمني المعتمد \
    من الطرفين مع الحفاظ على مستوى الجودة المطلوب في كل مرحلة من مراحل المشروع";

fn paragraph(jc: &str, text: &str) -> String {
    let jc = match jc {
        "" => String::new(),
        jc => format!("<w:jc w:val=\"{jc}\"/>"),
    };
    format!(
        "<w:p><w:pPr><w:bidi/>{jc}</w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>{text}</w:t></w:r></w:p>"
    )
}

/// [`ARABIC`] in the text, a cell, a text box, a note, a header and a footer,
/// aligned as `jc` says.
fn everywhere(jc: &str) -> Vec<u8> {
    const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    let part = |tag: &str, content: &str| {
        let head = head.replace("w:document", tag);
        format!("{head}{content}</{tag}>")
    };
    let text = paragraph(jc, ARABIC);
    let boxed = format!(
        "<w:p><w:r><w:drawing><wp:anchor behindDoc=\"0\" relativeHeight=\"2\" simplePos=\"0\" \
         locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"page\"><wp:posOffset>1270000</wp:posOffset></wp:positionH>\
         <wp:positionV relativeFrom=\"page\"><wp:posOffset>6270000</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"2540000\" cy=\"1808000\"/><wp:wrapNone/><wp:docPr id=\"2\" name=\"s\"/>\
         <a:graphic><a:graphicData uri=\"s\"><wps:wsp><wps:spPr>\
         <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"2540000\" cy=\"1808000\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"/></wps:spPr><wps:txbx><w:txbxContent>{text}</w:txbxContent>\
         </wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>\
         </w:r>{}</w:p>",
        note_reference("footnote", 1)
    );
    let cell = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
         <w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{text}</w:tc></w:tr></w:tbl>"
    );
    let body = format!(
        "{head}<w:body>{text}{cell}{boxed}<w:sectPr><w:headerReference w:type=\"default\" \
         r:id=\"rId1\"/><w:footerReference w:type=\"default\" r:id=\"rId2\"/>\
         <w:pgSz w:w=\"8000\" w:h=\"16838\"/><w:pgMar w:top=\"1800\" w:right=\"1200\" \
         w:bottom=\"1800\" w:left=\"1200\" w:header=\"600\" w:footer=\"600\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>"
    );
    let notes =
        note_separators("footnote", "") + &format!("<w:footnote w:id=\"1\">{}</w:footnote>", text);
    let kinds = ["header", "footer", "footnotes"].map(|kind| format!("{RELS}{kind}"));
    docx_of(
        &body,
        &[
            ("word/header1.xml", part("w:hdr", &text).as_bytes()),
            ("word/footer1.xml", part("w:ftr", &text).as_bytes()),
            ("word/footnotes.xml", part("w:footnotes", &notes).as_bytes()),
        ],
        &[
            ("rId1", &kinds[0], "header1.xml"),
            ("rId2", &kinds[1], "footer1.xml"),
            ("rId3", &kinds[2], "footnotes.xml"),
        ],
    )
}

fn laid_out(docx: &[u8]) -> Vec<PageBox> {
    let archive = format_docx::read_docx(docx).expect("read");
    let e = engine_with_editor_faces(archive.document);
    e.build_pages(1.0, false, None).expect("layout").0
}

/// The paragraphs of a page that hold more than a line, by where they stand.
fn places(page: &PageBox) -> Vec<(&'static str, &ParagraphBox)> {
    let mut all: Vec<(&'static str, &ParagraphBox)> = Vec::new();
    for b in &page.blocks {
        let place = match b {
            LayoutBlock::Paragraph(_) => "text",
            LayoutBlock::Table(_) => "cell",
        };
        layout::for_each_paragraph_in_blocks(std::slice::from_ref(b), &mut |p| {
            all.push((place, p))
        });
    }
    for (place, band) in [("header", &page.header), ("footer", &page.footer)] {
        let band = band.as_ref().expect(place);
        band.for_each_paragraph(&mut |p| all.push((place, p)));
    }
    for note in &page.footnotes.entries {
        note.for_each_paragraph(&mut |p| all.push(("note", p)));
    }
    for f in page.floats.iter().filter_map(|f| f.text_box.as_ref()) {
        layout::for_each_paragraph_in_blocks(&f.blocks, &mut |p| all.push(("text box", p)));
    }
    all.retain(|(_, p)| p.lines.len() > 1);
    all
}

/// How wide a line of [`ARABIC`] is without the space that hangs behind it.
fn ink(line: &LineBox) -> f32 {
    let end = line.runs.iter().map(|r| r.source_range.end).max();
    let ink = ARABIC[..end.expect("text") as usize].trim_end().len() as u32;
    let runs = line.runs.iter();
    let glyphs = runs.flat_map(|r| {
        r.glyphs
            .iter()
            .map(|g| (r.source_range.start + g.cluster, g))
    });
    glyphs
        .filter(|(at, _)| *at < ink)
        .map(|(_, g)| g.x_advance)
        .sum()
}

fn strokes(line: &LineBox) -> usize {
    let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
    glyphs.filter(|g| g.synthetic).count()
}

#[test]
fn letters_are_drawn_out_for_the_three_values_only_wherever_text_stands() {
    let lines = |jc: &str| {
        let pages = laid_out(&everywhere(jc));
        let found = places(&pages[0]);
        let mut names: Vec<_> = found.iter().map(|(place, _)| *place).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["cell", "footer", "header", "note", "text", "text box"],
            "{jc}"
        );
        let of = |(place, p): &(&'static str, &ParagraphBox)| {
            let (last, wrapped) = p.lines.split_last().expect("lines");
            let drawn = wrapped.iter().map(strokes).sum::<usize>();
            let width = p.lines.iter().map(ink).fold(0.0, f32::max);
            for (i, l) in wrapped.iter().enumerate() {
                assert!((ink(l) - width).abs() < 0.05, "{jc}, {place}, line {i}");
            }
            let full = (ink(last) - width).abs() < 0.05;
            assert_eq!(full, jc == "distribute", "{jc}, {place}: the last line");
            assert_eq!(strokes(last), 0, "{jc}, {place}: the last line");
            (*place, p.lines.len(), drawn)
        };
        found.iter().map(of).collect::<Vec<_>>()
    };
    let plain = lines("both");
    for (_, jc, draws_out) in WAYS {
        let shown = lines(jc);
        for ((place, count, drawn), (_, as_plain, _)) in shown.iter().zip(&plain) {
            assert_eq!(*drawn > 0, draws_out, "{jc}, {place}: {drawn} strokes");
            assert!(count >= as_plain, "{jc}, {place}: {count} lines");
        }
        let total = |all: &[(&str, usize, usize)]| all.iter().map(|p| p.1).sum::<usize>();
        let more = total(&shown) > total(&plain);
        assert_eq!(more, jc == "highKashida" || jc == "mediumKashida", "{jc}");
    }
}

fn read(e: &mut Engine) -> Option<Side> {
    match apply(e, Command::GetParagraphProperties) {
        Event::ParagraphProperties { values, .. } => values.align,
        other => panic!("{other:?}"),
    }
}

/// The dialog reads each way and sets it, and what the buttons show says it
/// too. The Justify button and its key make any of them `both`.
#[test]
fn the_dialog_and_the_buttons_know_every_way() {
    for (way, jc, _) in WAYS {
        let source = docx_with_styles(&paragraph(jc, ARABIC), "");
        let mut e = open(&source);
        caret(&mut e, 0, 0);
        assert_eq!(read(&mut e), Some(way));
        let shown = |e: &mut Engine| match e.selection_changed() {
            Event::SelectionChanged {
                paragraph_spacing, ..
            } => paragraph_spacing.align,
            other => panic!("{other:?}"),
        };
        assert_eq!(shown(&mut e), Some(way), "{jc}: the buttons");
        done(apply(&mut e, set_align(Side::Justify)));
        assert_eq!(read(&mut e), Some(Side::Justify));
        let as_both = parts_body(&save(&mut e));
        assert!(as_both.contains("<w:jc w:val=\"both\"/>"), "{as_both}");

        let mut e = open(&docx_with_styles(&paragraph("", ARABIC), ""));
        caret(&mut e, 0, 0);
        done(apply(&mut e, by_dialog(way)));
        assert_eq!(read(&mut e), Some(way), "{jc} by the dialog");
        assert_eq!(parts_body(&save(&mut e)), parts_body(&source));
        done(apply(&mut e, Command::Undo));
        assert_eq!(read(&mut e), Some(Side::Right), "the start of Arabic text");
    }
}

fn parts_body(docx: &[u8]) -> String {
    crate::review_record_tests::parts(docx)["word/document.xml"].clone()
}

fn set_align(align: Side) -> Command {
    Command::SetParagraphAlign { range: None, align }
}

fn by_dialog(align: Side) -> Command {
    let set = ParagraphValues {
        align: Some(align),
        ..ParagraphValues::default()
    };
    let from_style = Vec::new();
    Command::SetParagraphProperties {
        range: None,
        patch: Patch { set, from_style },
    }
}

/// Review mode records it, in the text, in a cell and in a header.
#[test]
fn it_is_a_recorded_change_that_can_be_taken_back() {
    let cell = |text: &str| {
        format!(
            "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
             <w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{text}</w:tc></w:tr></w:tbl>"
        )
    };
    for (way, ..) in WAYS {
        let text = paragraph("center", "نص الفقرة الأولى");
        let source = docx_with_styles(&format!("{text}{}{text}", cell(&text)), "");
        check(&source, &|e| {
            done(apply(e, Command::SelectAll));
            done(apply(e, by_dialog(way)));
        });
        let source = format_docx::test_fixtures::page_margins_docx(1440, 1440, 2, 0);
        check(&source, &|e| {
            let area = HeaderFooterArea::Header;
            let (page, slot) = (0, None);
            done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
            caret(e, 1, 3);
            done(apply(e, by_dialog(way)));
        });
    }
}

/// A drawn-out letter is one letter: the caret stops on both sides of it and
/// nowhere in its stroke, a click in there finds one of the two, and a copy
/// has no stroke in it.
#[test]
fn a_stroke_is_no_text() {
    let doc = |jc: &str| {
        let docx = docx_with_styles(&paragraph(jc, ARABIC), "");
        format_docx::read_docx(&docx).expect("read").document
    };
    let stops = |e: &Engine| {
        let geom = e.document_geometry().expect("geometry");
        let lines = geom.iter().flat_map(|l| &l.runs);
        let mut bytes: Vec<u32> = lines.flat_map(|r| &r.slots).map(|s| s.byte).collect();
        bytes.sort_unstable();
        bytes.dedup();
        bytes
    };
    let plain = engine_with_editor_faces(doc("both"));
    let mut e = engine_with_editor_faces(doc("highKashida"));
    assert_eq!(stops(&e), stops(&plain));

    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let p = pages[0].blocks[0].as_paragraph().expect("text");
    let line = &p.lines[0];
    assert!(strokes(line) > 5);
    let mut x = pages[0].margins.left + p.origin.x + line.origin.x;
    let y = pages[0].margins.top + p.origin.y + line.origin.y + line.baseline - 2.0;
    let scale = e.layout_cfg.as_ref().expect("a config").scale;
    for run in &line.runs {
        let stops: Vec<u32> = (run.glyphs.iter())
            .filter(|g| !g.synthetic)
            .map(|g| run.source_range.start + g.cluster)
            .chain([run.source_range.end])
            .collect();
        for g in &run.glyphs {
            if g.synthetic {
                let at = BridgePoint {
                    x: (x + g.x_advance / 2.0) * scale,
                    y: y * scale,
                };
                let Event::HitResult { pos, .. } = apply(&mut e, Command::HitTest { at }) else {
                    panic!("no place");
                };
                assert!(stops.contains(&pos.offset), "{pos:?}");
            }
            x += g.x_advance;
        }
    }
    done(apply(&mut e, Command::SelectAll));
    let copy = Command::GetSelectionAsClipboard { include_docx: None };
    let Event::ClipboardPayload { plain, html, .. } = apply(&mut e, copy) else {
        panic!("no copy");
    };
    assert!(
        plain.contains(ARABIC) && !plain.contains('\u{0640}'),
        "{plain}"
    );
    assert!(!html.contains('\u{0640}'), "{html}");
    assert!(html.contains("text-kashida:20%"), "{html}");
}

/// A column as wide as its text asks for holds the text: a line whose letters
/// are drawn out wraps before it is full, and the last line of `distribute`
/// is as wide as it is let.
#[test]
fn a_column_is_as_wide_as_its_text_asks() {
    let words = "نص الخلية الأولى";
    let widths = |jc: &str, text: &str| {
        let cell = |text: String| {
            format!("<w:tc><w:tcPr><w:tcW w:w=\"0\" w:type=\"auto\"/></w:tcPr>{text}</w:tc>")
        };
        let table = format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid/>\
             <w:tr>{}{}</w:tr></w:tbl>",
            cell(paragraph(jc, text)),
            cell(paragraph("", "و"))
        );
        let pages = laid_out(&docx_with_styles(&table, ""));
        let t = pages[0].blocks[0].as_table().expect("a table");
        let cell = &t.rows[0].cells[0];
        let p = cell.content[0].as_paragraph().expect("text");
        assert_eq!(p.lines.len(), 1, "{jc}: {text}");
        cell.size.width
    };
    for text in [words, "المستشفى"] {
        let plain = widths("", text);
        for (_, jc, _) in WAYS {
            let wide = widths(jc, text);
            assert!(
                wide >= plain - 0.1 && wide < plain * 1.3,
                "{jc}, {text}: {wide} beside {plain}"
            );
        }
    }
}
