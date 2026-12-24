//! Issue #328 — page borders, line numbers and drop caps, end to end:
//! `.docx` fixture → reader → layout (`PageBox::decor`) → display list
//! → PDF export.

use super::*;

/// Native engine with the Latin test face at scale 1 (1 layout unit =
/// 1 pt), like the PDF semantics scaffold.
pub(super) fn decor_engine(docx: &[u8]) -> Engine {
    let mut e = assemble_engine(None, None);
    let latin = LoadedFont::parse(
        "test-latin".to_string(),
        include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec(),
    )
    .expect("parse LiberationSans");
    e.fonts.insert("test-latin".to_string(), Arc::new(latin));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    let evt = e.load_docx_bytes(docx, "LoadDocx", None);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

fn pages_of(engine: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn pdf(engine: &Engine, profile: format_pdf::PdfProfile) -> Vec<u8> {
    match engine.do_export_pdf(profile) {
        Event::PdfExported { bytes, .. } => bytes,
        other => panic!("{profile:?}: export failed: {other:?}"),
    }
}

fn streams(pdf: &[u8]) -> String {
    format_pdf::test_support::content_streams(pdf)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// The fixture's border colour, `1F3864`.
const BORDER_RGBA: [u8; 4] = [0x1F, 0x38, 0x64, 255];

#[test]
fn page_borders_read_from_sect_pr() {
    let doc = format_docx::read_docx(&format_docx::test_fixtures::page_borders_docx())
        .expect("read")
        .document;
    let sections = doc.effective_sections();
    let b = sections[0].page_borders.as_ref().expect("pgBorders typed");
    assert_eq!(b.offset_from, engine::PageBorderOffset::Page);
    assert_eq!(b.display, engine::PageBorderDisplay::AllPages);
    let top = b.top.as_ref().expect("top edge");
    assert_eq!((top.size_eighth_pt, top.space_pt), (24, Some(24)));
    assert_eq!(top.color, Some(BORDER_RGBA));
    assert!(sections[0].line_numbering.is_none());
}

#[test]
fn page_borders_frame_every_page_inside_the_page_edge() {
    let engine = decor_engine(&format_docx::test_fixtures::page_borders_docx());
    let pages = pages_of(&engine);
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    let b = page.decor.borders.as_ref().expect("border box");
    /* `w:offsetFrom="page"`, `w:space="24"` on every edge: the outer side
    of the 3 pt lines is 24 pt inside each page edge (A4 = 595.3 × 841.9
    pt), their middle — where the box is — 1.5 pt further (issue #644). */
    assert_eq!((b.origin.x, b.origin.y), (25.5, 25.5));
    assert!((b.size.width - (page.size.width - 51.0)).abs() < 0.01);
    assert!((b.size.height - (page.size.height - 51.0)).abs() < 0.01);
    assert!(!b.behind, "zOrder defaults to front");
    assert!(page.decor.line_numbers.is_empty());

    /* The display list strokes four edges in the border colour, after
    (over) every glyph run. */
    let scene = render::scene::build_document_scene(&pages, 0.0);
    let strokes: Vec<usize> = scene
        .cmds
        .iter()
        .enumerate()
        .filter_map(|(i, c)| match c {
            render::scene::DisplayCmd::FillRect { paint, .. }
                if paint.solid_rgba8() == Some(BORDER_RGBA) =>
            {
                Some(i)
            }
            _ => None,
        })
        .collect();
    assert_eq!(strokes.len(), 4, "four edges");
    let last_glyphs = scene
        .cmds
        .iter()
        .rposition(|c| matches!(c, render::scene::DisplayCmd::DrawGlyphRun(_)))
        .expect("text painted");
    assert!(
        strokes[0] > last_glyphs,
        "front border paints over the text"
    );

    assert_eq!(
        format!("{:#018x}", layout::geometry_fingerprint(&pages)),
        PAGE_BORDERS_FINGERPRINT
    );
}

/// Pinned geometry (page + border box) of `page_borders_docx`. Issue
/// #702 — a word that fits only without its trailing space no longer
/// wraps; was `0xee4f7dac36d45f51`. Issue #644 — the border box moved in
/// by half its line; was `0xb03ff86d3f42044c`.
const PAGE_BORDERS_FINGERPRINT: &str = "0x46a7ffdcdc8653ca";

#[test]
fn page_border_display_and_z_order_follow_the_section() {
    let mut doc = format_docx::read_docx(&format_docx::test_fixtures::page_borders_docx())
        .expect("read")
        .document;
    /* Two pages (a page break), borders on the first page only, behind. */
    let mut blocks: Vec<engine::Block> = doc.blocks.iter().cloned().collect();
    blocks.push(engine::Block::Paragraph(engine::Paragraph {
        text: "\u{000C}second page".into(),
        ..Default::default()
    }));
    doc.blocks = blocks.into_iter().collect();
    let b = doc.body_section.page_borders.as_mut().expect("borders");
    b.display = engine::PageBorderDisplay::FirstPage;
    b.z_back = true;
    let mut engine = decor_engine(&format_docx::test_fixtures::page_borders_docx());
    engine.undo = UndoStack::new(doc, 100);
    let pages = pages_of(&engine);
    assert_eq!(pages.len(), 2);
    assert!(pages[0].decor.borders.as_ref().is_some_and(|b| b.behind));
    assert!(pages[1].decor.borders.is_none(), "display=firstPage");
    let scene = render::scene::build_document_scene(&pages[..1], 0.0);
    let first_stroke = scene
        .cmds
        .iter()
        .position(|c| {
            matches!(c, render::scene::DisplayCmd::FillRect { paint, .. }
                if paint.solid_rgba8() == Some(BORDER_RGBA))
        })
        .expect("stroke");
    let first_glyphs = scene
        .cmds
        .iter()
        .position(|c| matches!(c, render::scene::DisplayCmd::DrawGlyphRun(_)))
        .expect("text");
    assert!(
        first_stroke < first_glyphs,
        "zOrder=back paints under the text"
    );
}

#[test]
fn page_borders_reach_the_pdf_as_artifact_strokes() {
    let engine = decor_engine(&format_docx::test_fixtures::page_borders_docx());
    /* Untagged: four stroked lines in the border colour. */
    let plain = streams(&pdf(&engine, format_pdf::PdfProfile::Plain));
    let colour = "0.12156863 0.21960784 0.39215687 RG";
    assert!(plain.contains(colour), "border colour stroked: {plain}");
    /* Tagged: the strokes sit inside an artifact sequence. */
    let tagged = streams(&pdf(&engine, format_pdf::PdfProfile::Ua1));
    let at = tagged.find(colour).expect("tagged border stroke");
    let open = tagged[..at]
        .rfind("/Artifact BMC")
        .expect("artifact opened");
    assert!(
        !tagged[open..at].contains("EMC"),
        "border strokes are inside the artifact sequence"
    );
}

#[test]
fn line_numbering_reads_from_sect_pr() {
    let doc = format_docx::read_docx(&format_docx::test_fixtures::line_numbers_docx())
        .expect("read")
        .document;
    let n = doc.effective_sections()[0]
        .line_numbering
        .expect("lnNumType typed");
    assert_eq!(n.count_by, 1);
    assert_eq!(n.start, 0);
    assert_eq!(n.distance_pt, Some(18.0));
    assert_eq!(n.restart, engine::LineNumberRestart::NewPage);
}

#[test]
fn line_numbers_count_body_lines_and_skip_suppressed_paragraphs_and_tables() {
    let engine = decor_engine(&format_docx::test_fixtures::line_numbers_docx());
    let pages = pages_of(&engine);
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert!(page.decor.borders.is_none());
    /* Every line of the counted paragraphs, in order; the directly
    suppressed paragraph (block 2), the table cell and — issue #487 —
    the paragraph whose STYLE (`basedOn` chain) suppresses (block 5)
    take no number, and the count continues after them. */
    let counted: Vec<(&layout::ParagraphBox, &layout::LineBox)> = page
        .blocks
        .iter()
        .enumerate()
        .filter(|(j, _)| !matches!(*j, 2 | 5))
        .filter_map(|(_, b)| b.as_paragraph())
        .flat_map(|p| p.lines.iter().map(move |l| (p, l)))
        .collect();
    let numbers: Vec<&str> = page
        .decor
        .line_numbers
        .iter()
        .map(|n| n.text.as_str())
        .collect();
    let expected: Vec<String> = (1..=counted.len()).map(|n| n.to_string()).collect();
    assert_eq!(numbers, expected);
    assert!(counted.len() >= 5, "the fixture wraps: {}", counted.len());
    /* Right-aligned `w:distance` (18 pt) left of the text column, on
    each line's baseline. */
    let column_left = page.margins.left;
    for (n, (p, l)) in page.decor.line_numbers.iter().zip(&counted) {
        let right = n.line.origin.x + n.line.width;
        assert!((right - (column_left - 18.0)).abs() < 0.01, "{right}");
        let line_baseline = page.margins.top + p.origin.y + l.origin.y + l.baseline;
        assert!((n.line.origin.y + n.line.baseline - line_baseline).abs() < 0.01);
        /* Issue #487 — the `LineNumber` character style (10 pt, grey),
        not docDefaults' 11 pt black. */
        assert_eq!(n.line.runs[0].attrs.px_size, 10.0);
        assert_eq!(n.line.runs[0].attrs.color, [0x7F, 0x7F, 0x7F, 255]);
    }
    assert_eq!(
        format!("{:#018x}", layout::geometry_fingerprint(&pages)),
        LINE_NUMBERS_FINGERPRINT
    );
}

/// Pinned geometry (page + numbers) of `line_numbers_docx`. Issue #702 —
/// a word that fits only without its trailing space no longer wraps; was
/// `0x526587202909f420`. Issue #864 — the fixture's one-column table is as
/// wide as its cell's `<w:tcW>` (200 pt), not stretched to the margins; was
/// `0xf865d0cd18ea417a`. Issue #925 — no style of the fixture names a cell
/// margin, so the cell's text stands at its edge; was `0x41597f5816d56947`.
const LINE_NUMBERS_FINGERPRINT: &str = "0x749a37c19511c954";

/// Issue #487 — a right-to-left section numbers its lines in the RIGHT
/// margin: each number starts `w:distance` past the text column's right edge
/// (measured in Word's own page rendering: 18 pt, as on the left of a
/// left-to-right section), on the line's baseline, the same lines counted.
/// With several columns the edge is that of the line's own column.
#[test]
fn a_right_to_left_section_numbers_its_lines_on_the_right() {
    let mut engine = decor_engine(&format_docx::test_fixtures::line_numbers_docx());
    let ltr: Vec<(String, f32)> = pages_of(&engine)[0]
        .decor
        .line_numbers
        .iter()
        .map(|n| (n.text.clone(), n.line.origin.y))
        .collect();
    let mut doc = engine.undo.current().clone();
    doc.body_section.bidi = true;
    engine.undo.push(doc.clone());
    let pages = pages_of(&engine);
    let page = &pages[0];
    let text_right = page.size.width - page.margins.right;
    let got: Vec<(String, f32)> = page
        .decor
        .line_numbers
        .iter()
        .map(|n| (n.text.clone(), n.line.origin.y))
        .collect();
    assert_eq!(got, ltr, "the same lines, the same count");
    for n in &page.decor.line_numbers {
        assert!(
            (n.line.origin.x - (text_right + 18.0)).abs() < 0.01,
            "{} at {}, the text ends at {text_right}",
            n.text,
            n.line.origin.x
        );
    }

    /* Two columns: the first one is the rightmost, its numbers in the right
    margin; those of the second lie in the gap between the two. */
    doc.body_section.columns = engine::ColumnSpec::equal(2, 48.0);
    for _ in 0..12 {
        let more = doc.blocks[0].clone();
        doc.blocks.push_front(more);
    }
    engine.undo.push(doc);
    let pages = pages_of(&engine);
    let page = &pages[0];
    let mut edges: Vec<f32> = Vec::new();
    for n in &page.decor.line_numbers {
        let edge = n.line.origin.x - 18.0 - page.margins.left;
        if !edges.iter().any(|e| (e - edge).abs() < 0.01) {
            edges.push(edge);
        }
    }
    let layout = &page.decor.columns[0].layout;
    let want: Vec<f32> = layout.bands().iter().map(|b| b.right()).collect();
    assert_eq!(edges.len(), want.len(), "{edges:?}, want {want:?}");
    for (got, want) in edges.iter().zip(&want) {
        assert!((got - want).abs() < 0.01, "{edges:?}, want {want:?}");
    }
}

/// Issue #487 — `w:suppressLineNumbers` on a paragraph STYLE is read
/// into the style table (and through the `basedOn` chain into the
/// paragraph's resolved properties), and the paragraph's own element
/// beats it either way (`w:val="0"` numbers a paragraph whose style
/// suppresses).
#[test]
fn style_suppress_line_numbers_cascades_and_a_direct_off_overrides_it() {
    let doc = format_docx::read_docx(&format_docx::test_fixtures::line_numbers_docx())
        .expect("read")
        .document;
    assert_eq!(
        doc.styles["NoNumbers"].para.suppress_line_numbers,
        Some(true)
    );
    assert_eq!(
        doc.styles["NoNumbersChild"].para.suppress_line_numbers,
        None
    );
    let styled = doc
        .blocks
        .iter()
        .filter_map(engine::Block::as_paragraph)
        .find(|p| p.text == format_docx::test_fixtures::STYLE_SUPPRESSED_TEXT)
        .expect("styled paragraph");
    assert_eq!(styled.props.suppress_line_numbers, Some(true));
    assert!(styled.direct_overrides.suppress_line_numbers.is_none());

    let styled_p = |text: &str, direct: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"NoNumbers\"/>{direct}</w:pPr>\
             <w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let body = format!(
        "{}{}",
        styled_p("Suppressed by its style.", ""),
        styled_p("Numbered anyway.", "<w:suppressLineNumbers w:val=\"0\"/>"),
    );
    let docx = format_docx::test_fixtures::package_with_styles(
        &body,
        "<w:lnNumType w:countBy=\"1\" w:distance=\"360\"/>",
        format_docx::test_fixtures::LINE_NUMBER_STYLES,
    );
    let pages = pages_of(&decor_engine(&docx));
    let numbers: Vec<&str> = pages[0]
        .decor
        .line_numbers
        .iter()
        .map(|n| n.text.as_str())
        .collect();
    assert_eq!(numbers, ["1"], "only the direct-off paragraph is numbered");
    let second = pages[0].blocks[1].as_paragraph().expect("paragraph");
    let (n, line) = (&pages[0].decor.line_numbers[0], &second.lines[0]);
    let line_baseline = pages[0].margins.top + second.origin.y + line.origin.y + line.baseline;
    assert!((n.line.origin.y + n.line.baseline - line_baseline).abs() < 0.01);
}

/// The numbers' run attributes of the first page of a one-paragraph
/// document numbered under `extra_styles`.
fn number_attrs(extra_styles: &str) -> layout::TextAttrs {
    let docx = format_docx::test_fixtures::package_with_styles(
        "<w:p><w:r><w:t>Numbered.</w:t></w:r></w:p>",
        "<w:lnNumType w:countBy=\"1\" w:distance=\"360\"/>",
        extra_styles,
    );
    let pages = pages_of(&decor_engine(&docx));
    pages[0].decor.line_numbers[0].line.runs[0].attrs
}

/// Issue #487 — the numbers paint in the `LineNumber` character style
/// when the document defines it: found by its Word id or — a localized
/// id — by its built-in name, the `basedOn` chain folded root-first, size
/// / colour / weight / slant honoured; without it they take the document
/// defaults (11 pt, black).
#[test]
fn line_numbers_paint_in_the_line_number_character_style() {
    let defaults = number_attrs("");
    assert_eq!(defaults.px_size, 11.0);
    assert_eq!(defaults.color, [0, 0, 0, 255]);
    assert!(!defaults.faux_bold && !defaults.faux_italic);

    let doc = format_docx::read_docx(&format_docx::test_fixtures::line_numbers_docx())
        .expect("read")
        .document;
    let style = doc.line_number_style.as_ref().expect("LineNumber read");
    assert_eq!(style.font_size, Some(10.0));
    assert_eq!(style.color, Some([0x7F, 0x7F, 0x7F, 255]));

    /* A chain: the leaf sets the size, the base the weight + slant. */
    let chained = number_attrs(
        "<w:style w:type=\"character\" w:styleId=\"Base\"><w:name w:val=\"Base\"/>\
         <w:rPr><w:b/><w:i/><w:color w:val=\"C00000\"/></w:rPr></w:style>\
         <w:style w:type=\"character\" w:styleId=\"LineNumber\">\
         <w:name w:val=\"line number\"/><w:basedOn w:val=\"Base\"/>\
         <w:rPr><w:sz w:val=\"16\"/></w:rPr></w:style>",
    );
    assert_eq!(chained.px_size, 8.0);
    assert_eq!(chained.color, [0xC0, 0, 0, 255]);
    assert!(chained.faux_bold && chained.faux_italic, "{chained:?}");

    /* A localized id is found by the built-in name. */
    let localized = number_attrs(
        "<w:style w:type=\"character\" w:styleId=\"Zeilennummer\">\
         <w:name w:val=\"Line Number\"/><w:rPr><w:sz w:val=\"18\"/></w:rPr></w:style>",
    );
    assert_eq!(localized.px_size, 9.0);

    /* A PARAGRAPH style of that id is not the character style. */
    let paragraph_style = number_attrs(
        "<w:style w:type=\"paragraph\" w:styleId=\"LineNumber\">\
         <w:name w:val=\"line number\"/><w:rPr><w:sz w:val=\"16\"/></w:rPr></w:style>",
    );
    assert_eq!(paragraph_style.px_size, 11.0);
}

/// The line-number strings of each page of `doc`.
fn numbers_per_page(doc: DocumentTree) -> Vec<Vec<String>> {
    let mut engine = decor_engine(&format_docx::test_fixtures::line_numbers_docx());
    engine.undo = UndoStack::new(doc, 100);
    pages_of(&engine)
        .iter()
        .map(|p| {
            p.decor
                .line_numbers
                .iter()
                .map(|n| n.text.clone())
                .collect()
        })
        .collect()
}

#[test]
fn line_numbers_honour_count_by_start_and_restart() {
    let mut doc = format_docx::read_docx(&format_docx::test_fixtures::line_numbers_docx())
        .expect("read")
        .document;
    /* A page break before two more one-line paragraphs; count by 2
    starting at 10 (`w:start` is zero-based: 9). */
    let mut blocks: Vec<engine::Block> = doc.blocks.iter().cloned().collect();
    for text in ["\u{000C}one", "two"] {
        blocks.push(engine::Block::Paragraph(engine::Paragraph {
            text: text.into(),
            ..Default::default()
        }));
    }
    doc.blocks = blocks.into_iter().collect();
    let n = doc.body_section.line_numbering.as_mut().expect("numbering");
    n.count_by = 2;
    n.start = 9;
    let per_page = numbers_per_page(doc.clone());
    assert_eq!(per_page.len(), 2, "{per_page:?}");
    /* Only even numbers show, from 10; page 2 restarts (`newPage`). */
    assert_eq!(per_page[0].first().map(String::as_str), Some("10"));
    assert!(
        per_page[0]
            .iter()
            .all(|t| t.parse::<u32>().unwrap() % 2 == 0)
    );
    assert_eq!(per_page[1].first().map(String::as_str), Some("10"));
    /* `continuous` carries the count over the page break. */
    doc.body_section.line_numbering.as_mut().unwrap().restart =
        engine::LineNumberRestart::Continuous;
    let continuous = numbers_per_page(doc);
    let last_p1: u32 = continuous[0].last().unwrap().parse().unwrap();
    assert!(
        continuous[1]
            .iter()
            .all(|t| t.parse::<u32>().unwrap() > last_p1),
        "{continuous:?}"
    );
}

#[test]
fn line_numbers_reach_the_pdf_as_layout_artifact_text() {
    let engine = decor_engine(&format_docx::test_fixtures::line_numbers_docx());
    let tagged = streams(&pdf(&engine, format_pdf::PdfProfile::Ua1));
    assert!(
        tagged.contains("/Type /Layout"),
        "line numbers are a layout artifact"
    );
    /* The untagged export shows the numbers: one more text object (and
    more shown strings) than the document without numbering. */
    let plain = streams(&pdf(&engine, format_pdf::PdfProfile::Plain));
    let mut doc = format_docx::read_docx(&format_docx::test_fixtures::line_numbers_docx())
        .expect("read")
        .document;
    doc.body_section.line_numbering = None;
    let mut bare = decor_engine(&format_docx::test_fixtures::line_numbers_docx());
    bare.undo = UndoStack::new(doc, 100);
    let without = streams(&pdf(&bare, format_pdf::PdfProfile::Plain));
    assert_eq!(
        plain.matches("BT").count(),
        without.matches("BT").count() + 1
    );
    assert!(plain.matches("Tj").count() > without.matches("Tj").count());
}

/// A zero-edit save replays the `<w:sectPr>` bytes; a page-setup change
/// regenerates the element, and the regenerated one still carries the
/// typed `<w:pgBorders>` / `<w:lnNumType>`.
#[test]
fn regenerated_sect_pr_keeps_page_borders_and_line_numbering() {
    for fixture in [
        format_docx::test_fixtures::page_borders_docx(),
        format_docx::test_fixtures::line_numbers_docx(),
    ] {
        let doc = format_docx::read_docx(&fixture).expect("read").document;
        let before = doc.body_section.clone();
        let zero = format_docx::save_docx(&doc).expect("save");
        let again = format_docx::read_docx(&zero).expect("re-read").document;
        assert_eq!(again.body_section.without_source(), before.without_source());

        let mut edited = doc.clone();
        edited.body_section.geometry.margin_left += 36.0;
        let saved = format_docx::save_docx(&edited).expect("save edited");
        let back = format_docx::read_docx(&saved)
            .expect("re-read edited")
            .document;
        assert_eq!(back.body_section.page_borders, before.page_borders);
        assert_eq!(back.body_section.line_numbering, before.line_numbering);
        assert_ne!(
            back.body_section.source_xml, before.source_xml,
            "the sectPr regenerated"
        );
    }
}

fn line_text_width(l: &layout::LineBox) -> f32 {
    l.runs
        .iter()
        .flat_map(|r| r.glyphs.iter())
        .map(|g| g.x_advance)
        .sum()
}

#[test]
fn drop_cap_frame_reads_from_the_ppr_grab_bag() {
    let doc = format_docx::read_docx(&format_docx::test_fixtures::drop_cap_docx())
        .expect("read")
        .document;
    let caps: Vec<Option<engine::DropCap>> = doc
        .blocks
        .iter()
        .filter_map(engine::Block::as_paragraph)
        .map(|p| engine::page_decor::drop_cap_from_bag(&p.props.grab_bag))
        .collect();
    assert_eq!(caps.len(), 4);
    assert_eq!(
        caps[0].map(|c| (c.kind, c.lines, c.h_space_pt)),
        Some((engine::DropCapKind::Drop, 3, 3.6))
    );
    assert!(caps[1].is_none());
    assert_eq!(
        caps[2].map(|c| (c.kind, c.lines)),
        Some((engine::DropCapKind::Margin, 2))
    );
    assert!(caps[3].is_none());
}

#[test]
fn drop_cap_wraps_the_first_lines_of_its_paragraph() {
    let engine = decor_engine(&format_docx::test_fixtures::drop_cap_docx());
    let pages = pages_of(&engine);
    assert_eq!(pages.len(), 1);
    let blocks: Vec<&layout::ParagraphBox> = pages[0]
        .blocks
        .iter()
        .filter_map(LayoutBlock::as_paragraph)
        .collect();
    assert_eq!(blocks.len(), 4, "frame + anchor, twice");
    let (cap, anchor) = (blocks[0], blocks[1]);
    /* The frame takes no flow height: the anchor starts at its top. */
    assert_eq!(cap.size.height, 0.0);
    assert!((anchor.origin.y - cap.origin.y).abs() < 0.01);
    assert!(anchor.lines.len() > 4, "the anchor wraps past the cap");
    let cap_line = &cap.lines[0];
    let cap_right = cap_line.origin.x + line_text_width(cap_line);
    /* Lines 1-3 start right of the cap (plus w:hSpace), line 4 is back
    at the column edge. */
    for l in &anchor.lines[..3] {
        assert!(
            l.origin.x >= cap_right + 3.6 - 0.01,
            "{} < {cap_right}",
            l.origin.x
        );
    }
    assert!(anchor.lines[3].origin.x < 1.0);
    /* The cap's baseline sits on line 3's. */
    let cap_base = cap.origin.y + cap_line.origin.y + cap_line.baseline;
    let l3 = &anchor.lines[2];
    assert!((cap_base - (anchor.origin.y + l3.origin.y + l3.baseline)).abs() < 0.01);

    /* The margin cap hangs left of the column; its paragraph keeps the
    full width; baseline on line 2. */
    let (mcap, manchor) = (blocks[2], blocks[3]);
    assert_eq!(mcap.size.height, 0.0);
    let ml = &mcap.lines[0];
    assert!(ml.origin.x + line_text_width(ml) <= -3.6 + 0.01);
    assert!(manchor.lines.iter().all(|l| l.origin.x < 1.0));
    let mbase = mcap.origin.y + ml.origin.y + ml.baseline;
    let m2 = &manchor.lines[1];
    assert!((mbase - (manchor.origin.y + m2.origin.y + m2.baseline)).abs() < 0.01);

    assert_eq!(
        format!("{:#018x}", layout::geometry_fingerprint(&pages)),
        DROP_CAP_FINGERPRINT
    );
}

/// Word lowers the letter onto the line it stands on (`w:position`, issue
/// #855): that is the line it gets here, not one further down.
#[test]
fn a_lowered_letter_stands_on_its_line() {
    for half_points in [None, Some(-14), Some(6)] {
        let mut engine = decor_engine(&format_docx::test_fixtures::drop_cap_docx());
        let mut doc = engine.undo.current().clone();
        for block in [0, 2] {
            let letter = doc.blocks[block].as_paragraph_mut().expect("a frame");
            for run in &mut letter.spans {
                run.style.advanced.position_half_pt = half_points;
            }
        }
        engine.undo = UndoStack::new(doc, 100);
        let pages = pages_of(&engine);
        let blocks: Vec<&layout::ParagraphBox> = pages[0]
            .blocks
            .iter()
            .filter_map(LayoutBlock::as_paragraph)
            .collect();
        for (frame, text, line) in [(0, 1, 2), (2, 3, 1)] {
            let letter = &blocks[frame].lines[0];
            let raised = letter.runs[0].attrs.baseline_shift_px;
            assert_eq!(raised, half_points.unwrap_or(0) as f32 / 2.0);
            let stands = blocks[frame].origin.y + letter.origin.y + letter.baseline - raised;
            let line = &blocks[text].lines[line];
            let on = blocks[text].origin.y + line.origin.y + line.baseline;
            assert!(
                (stands - on).abs() < 0.01,
                "{half_points:?}: {stands}, {on}"
            );
        }
    }
}

/// Pinned geometry of `drop_cap_docx`. Issue #702 — a word that fits
/// only without its trailing space no longer wraps; was
/// `0xff4a28c0d2fa2602`.
const DROP_CAP_FINGERPRINT: &str = "0x8df738d264621040";

/// veraPDF probe: the three decoration fixtures exported as PDF/A-1b
/// (untagged) and PDF/UA-1 (tagged — the borders and numbers must be
/// artifacts), into `$PDF_DECOR_OUT/<profile>/<name>.pdf`. Run with
/// `--ignored`, then `verapdf --flavour 1b|ua1` over the files.
#[test]
#[ignore]
fn write_page_decor_exports() {
    let Ok(out) = std::env::var("PDF_DECOR_OUT") else {
        eprintln!("PDF_DECOR_OUT unset — nothing written");
        return;
    };
    let fixtures = [
        (
            "page_borders",
            format_docx::test_fixtures::page_borders_docx(),
        ),
        (
            "line_numbers",
            format_docx::test_fixtures::line_numbers_docx(),
        ),
        ("drop_cap", format_docx::test_fixtures::drop_cap_docx()),
        /* Issue #487 — every line style as pieces. */
        (
            "border_styles",
            format_docx::test_fixtures::border_styles_docx(),
        ),
    ];
    for (label, profile) in [
        ("1b", format_pdf::PdfProfile::A1b),
        ("ua1", format_pdf::PdfProfile::Ua1),
    ] {
        let dir = std::path::Path::new(&out).join(label);
        std::fs::create_dir_all(&dir).expect("out dir");
        for (name, docx) in &fixtures {
            let engine = decor_engine(docx);
            std::fs::write(dir.join(format!("{name}.pdf")), pdf(&engine, profile))
                .expect("write pdf");
        }
    }
}

/* ===================================================================
Issue #487 — border line styles, end to end: `border_styles.docx` (a
double page border + one paragraph per `ST_Border` line style) →
reader → layout → display list → PDF, all through the ONE border-stroke
routine (`layout::border_paint`).
==================================================================== */

/// `border_styles.docx`'s page-border colour, `8B0000`.
const PAGE_BORDER_RGBA: [u8; 4] = [0x8B, 0, 0, 255];

/// `(x0, y0, x1, y1)` of every filled rect in `rgba`.
fn fill_rects(scene: &render::scene::DisplayList, rgba: [u8; 4]) -> Vec<[f64; 4]> {
    scene
        .cmds
        .iter()
        .filter_map(|c| match c {
            render::scene::DisplayCmd::FillRect { rect, paint }
                if paint.solid_rgba8() == Some(rgba) =>
            {
                Some([rect.x0, rect.y0, rect.x1, rect.y1])
            }
            _ => None,
        })
        .collect()
}

#[test]
fn border_styles_read_canonically_and_classify() {
    let doc = format_docx::read_docx(&format_docx::test_fixtures::border_styles_docx())
        .expect("read")
        .document;
    let b = doc.body_section.page_borders.as_ref().expect("pgBorders");
    assert_eq!(b.offset_from, engine::PageBorderOffset::Text);
    assert!(!b.has_art);
    assert_eq!(
        b.top.as_ref().map(|s| s.style.line()),
        Some(engine::BorderLine::Double)
    );
    let paras: Vec<&engine::Paragraph> = doc
        .blocks
        .iter()
        .filter_map(engine::Block::as_paragraph)
        .collect();
    assert_eq!(
        paras.len(),
        format_docx::test_fixtures::BORDER_STYLE_PARAS.len()
    );
    for (para, (style, sz)) in paras
        .iter()
        .zip(format_docx::test_fixtures::BORDER_STYLE_PARAS)
    {
        let top = para
            .props
            .borders
            .as_ref()
            .and_then(|b| b.top.as_ref())
            .expect("pBdr top");
        assert_eq!(top.style.token(), style, "canonical spelling kept");
        assert_eq!(top.size_eighth_pt, sz);
        assert_ne!(top.style.line(), engine::BorderLine::Art, "{style}");
    }
}

/// The box of every glyph run of `para`, absolute on its page: the run's
/// advance by its line's band.
fn glyph_run_boxes(para: &layout::ParagraphBox, base_x: f32, base_y: f32) -> Vec<[f64; 4]> {
    let mut out = Vec::new();
    for line in &para.lines {
        let mut x = base_x + para.origin.x + line.origin.x;
        let y = base_y + para.origin.y + line.origin.y;
        for run in &line.runs {
            let w: f32 = run.glyphs.iter().map(|g| g.x_advance).sum();
            out.push([x, y, x + w, y + line.height].map(f64::from));
            x += w;
        }
    }
    out
}

fn overlap(a: &[f64; 4], b: &[f64; 4]) -> bool {
    let eps = 1e-3;
    a[0] < b[2] - eps && b[0] < a[2] - eps && a[1] < b[3] - eps && b[1] < a[3] - eps
}

#[test]
fn styled_borders_reach_the_display_list_as_their_pattern() {
    let engine = decor_engine(&format_docx::test_fixtures::border_styles_docx());
    let pages = pages_of(&engine);
    let page = &pages[0];
    let scene = render::scene::build_document_scene(&pages[..1], 0.0);

    /* `w:offsetFrom="text"` + `w:space="24"`: the inner side of the
    border is 24 pt outside the 72 pt margins, the middle of its 4.5 pt
    2.25 further (issue #644). */
    let b = page.decor.borders.as_ref().expect("border box");
    assert_eq!((b.origin.x, b.origin.y), (45.75, 45.75));
    /* The double page border: two lines per edge, each as wide as the
    gap between them (sz 12 = 1.5 px at scale 1, drawn as two whole ones),
    the outer one passing the inner one at the corners — two concentric
    rectangles. */
    let page_rects = fill_rects(&scene, PAGE_BORDER_RGBA);
    assert_eq!(page_rects.len(), 8, "{page_rects:?}");
    let ([ox0, oy0, ox1, oy1], [ix0, iy0, ix1, _]) = (page_rects[0], page_rects[1]);
    let w = 2.0;
    assert!((oy1 - oy0 - w).abs() < 1e-4, "line width");
    assert!((iy0 - oy1 - w).abs() < 1e-3, "gap = width");
    assert!(ox0 < ix0 && ox1 > ix1, "the outer line passes the corners");

    /* Every paragraph edge is lowered by the shared routine, piece for
    piece (issue #648: `layout::paragraph_decor` places it). */
    let rects = fill_rects(&scene, [0x1F, 0x38, 0x64, 255]);
    let (content_x, content_y) = (page.margins.left, page.margins.top);
    let units = layout::BorderUnits::screen(1.0);
    let mut expected = Vec::new();
    let mut per_para = Vec::new();
    for (i, block) in page.blocks.iter().enumerate() {
        let before = expected.len();
        let decor = layout::paragraph_decor(&page.blocks, i, units, None);
        assert_eq!(decor.edges.len(), 4, "every style differs: no grouping");
        for e in &decor.edges {
            e.pieces([content_x, content_y], units, &mut |p| {
                let (l, t, r, b) = p.rect();
                expected.push([l as f64, t as f64, r as f64, b as f64]);
            });
        }
        per_para.push(expected.len() - before);
        /* Issue #648 — no border pixel lands on the text: `w:space` = 4 pt
        keeps every piece clear of the paragraph's glyph run boxes. */
        let para = block.as_paragraph().expect("only paragraphs");
        let runs = glyph_run_boxes(para, content_x, content_y);
        assert!(!runs.is_empty());
        for piece in &expected[before..] {
            for run in &runs {
                assert!(
                    !overlap(piece, run),
                    "paragraph {i}: border {piece:?} on the text {run:?}"
                );
            }
        }
    }
    assert_eq!(rects, expected, "the scene is the routine's output");
    /* Per style: dashes and waves tile many pieces, a triple is three
    lines per edge, a thin / thick pair two, a three-line compound
    three. */
    let n = |style: &str| {
        let i = format_docx::test_fixtures::BORDER_STYLE_PARAS
            .iter()
            .position(|(s, _)| *s == style)
            .expect("style in fixture");
        per_para[i]
    };
    for patterned in [
        "dashed",
        "dotted",
        "dashSmallGap",
        "dotDash",
        "dotDotDash",
        "wave",
        "doubleWave",
    ] {
        assert!(n(patterned) > 40, "{patterned}: {}", n(patterned));
    }
    assert!(n("dotted") > n("dashed"), "dots are denser than dashes");
    assert_eq!(n("triple"), 12);
    assert_eq!(n("thinThickSmallGap"), 8);
    assert_eq!(n("thickThinLargeGap"), 8);
    assert_eq!(n("thinThickThinMediumGap"), 12);
    /* Two waves per edge, around a slightly larger box (issue #648). */
    let (one, two) = (n("wave"), n("doubleWave"));
    assert!((2 * one..=2 * one + one / 10).contains(&two), "{one} {two}");
}

#[test]
fn styled_borders_stroke_their_pattern_in_the_pdf_as_artifacts() {
    let engine = decor_engine(&format_docx::test_fixtures::border_styles_docx());
    let plain = streams(&pdf(&engine, format_pdf::PdfProfile::Plain));
    /* The double page border: one colour, one width (1.5 pt in PDF
    units), so one path of two segments per edge. */
    let page_colour = "0.54509807 0 0 RG\n";
    let boxes: Vec<&str> = plain
        .match_indices(page_colour)
        .map(|(at, _)| {
            let rest = &plain[at + page_colour.len()..];
            &rest[..rest.find("\nS").expect("stroked") + 1]
        })
        .collect();
    assert_eq!(boxes.len(), 1, "one page border");
    assert!(boxes[0].starts_with("1.5 w\n"), "{}", boxes[0]);
    assert_eq!(boxes[0].matches(" m\n").count(), 8, "{}", boxes[0]);
    assert_eq!(boxes[0].matches(" l\n").count(), 8, "{}", boxes[0]);
    /* The first paragraph's box is dashed (sz 8 = 1 pt): one width, many
    dashes, one stroke. */
    let para_colour = "0.12156863 0.21960784 0.39215687 RG\n";
    let at = plain.find(para_colour).expect("paragraph border");
    let rest = &plain[at + para_colour.len()..];
    let dashed = &rest[..rest.find("\nS").expect("stroked") + 1];
    assert!(dashed.starts_with("1 w\n"), "{dashed}");
    assert!(dashed.matches(" m\n").count() > 80, "{dashed}");
    assert_eq!(dashed.matches(" w\n").count(), 1);

    /* Tagged: every border stroke sits inside an artifact sequence. */
    let tagged = streams(&pdf(&engine, format_pdf::PdfProfile::Ua1));
    let mut seen = 0;
    for colour in [page_colour, para_colour] {
        for (at, _) in tagged.match_indices(colour) {
            let open = tagged[..at].rfind("/Artifact").expect("artifact opened");
            assert!(
                !tagged[open..at].contains("EMC"),
                "border stroke at {at} is outside an artifact"
            );
            seen += 1;
        }
    }
    assert_eq!(
        seen,
        1 + format_docx::test_fixtures::BORDER_STYLE_PARAS.len(),
        "one colour change per box"
    );
}

/// Pinned geometry (page + border box) of `border_styles_docx`. Issue
/// #648 — every paragraph makes room for its box; was `0xea5695df63fb6b8c`.
/// Issue #644 — Word's own band widths (the thin lines of a compound
/// border are 0.75 pt whatever `w:sz` says), and the page border's inner
/// side at its distance; was `0xa8f926777d486954`.
const BORDER_STYLES_FINGERPRINT: &str = "0x1c4b5241c287f1fe";

#[test]
fn border_styles_geometry_is_pinned() {
    let engine = decor_engine(&format_docx::test_fixtures::border_styles_docx());
    let pages = pages_of(&engine);
    assert_eq!(pages.len(), 1);
    assert_eq!(
        format!("{:#018x}", layout::geometry_fingerprint(&pages)),
        BORDER_STYLES_FINGERPRINT
    );
}

/// Table cell and table-outer edges share the routine: every edge of
/// `table_borders_double.docx` (double table borders, double cell top /
/// bottom) paints two lines on screen and two segments in the PDF.
/// Issue #356 — the table perimeter is folded into the cells
/// (`engine::resolve_table_format`), so the one-cell table paints its box
/// once: the cell's own top / bottom, the table's left / right. Issue #875 —
/// and the box has room: its 3 pt above the text and below it.
#[test]
fn a_double_table_border_paints_two_lines_per_edge() {
    let engine = decor_engine(include_bytes!(
        "../../format-docx/tests/fixtures/table_borders_double.docx"
    ));
    let pages = pages_of(&engine);
    let table = pages[0]
        .blocks
        .iter()
        .find_map(layout::LayoutBlock::as_table)
        .expect("a table");
    let painted = |b: &engine::CellBorders| {
        [&b.top, &b.left, &b.bottom, &b.right]
            .into_iter()
            .flatten()
            .filter(|s| s.style.line() != engine::BorderLine::None)
            .inspect(|s| assert_eq!(s.style.line(), engine::BorderLine::Double))
            .count()
    };
    let edges = table
        .rows
        .iter()
        .flat_map(|r| r.cells.iter())
        .map(|c| painted(&c.borders))
        .sum::<usize>();
    assert_eq!(edges, 4, "the box's four edges, each painted once");
    let cell = &table.rows[0].cells[0];
    let text: f32 = cell.content.iter().map(|b| b.size().height).sum();
    let margins = 2.0 * (cell.padding_top - 3.0);
    assert_eq!(cell.padding_top, cell.padding_bottom);
    /* Issue #932 — the file has no styles part: Word's 8 pt after its one
    paragraph. */
    assert!((table.size.height - (text + 8.0 + margins + 6.0)).abs() < 0.01);
    let scene = render::scene::build_document_scene(&pages[..1], 0.0);
    assert_eq!(fill_rects(&scene, [0, 0, 0, 255]).len(), 2 * edges);
    let plain = streams(&pdf(&engine, format_pdf::PdfProfile::Plain));
    /* sz 8: two 1 pt lines per edge, one path. */
    let strokes: Vec<&str> = plain
        .match_indices("0 0 0 RG\n")
        .map(|(at, _)| {
            let rest = &plain[at..];
            &rest[..rest.find("\nS").expect("stroked") + 1]
        })
        .collect();
    assert_eq!(strokes.len(), 1);
    assert_eq!(strokes[0].matches(" m\n").count(), 2 * edges);
}
