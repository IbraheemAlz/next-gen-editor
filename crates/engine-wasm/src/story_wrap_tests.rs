//! Issue #138 - text runs around the objects of its own story: a logo in a
//! letterhead, a picture in a table cell. Issue #1283 - and only where an inch
//! is left beside them.

use super::*;
use format_docx::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of};

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// A page of 600 x 800 pt with margins of 60 pt and bands 30 pt from its edges.
const TEXT_WIDTH: f32 = 480.0;

/// A rectangle, in points: `across` and `down` name what they are measured
/// from. The text keeps `apart` from it on both sides.
pub(super) struct Object<'a> {
    pub(super) size: (i32, i32),
    pub(super) across: (&'a str, i32),
    pub(super) down: (&'a str, i32),
    pub(super) apart: i32,
    pub(super) wrap: &'a str,
}

pub(super) const LOGO: Object<'_> = Object {
    size: (100, 60),
    across: ("column", 0),
    down: ("paragraph", 0),
    apart: 10,
    wrap: "<wp:wrapSquare wrapText=\"bothSides\"/>",
};

impl Object<'_> {
    pub(super) fn run(&self) -> String {
        let emu = |pt: i32| pt * 12_700;
        let ((w, h), apart) = (self.size, emu(self.apart));
        let (w, h) = (emu(w), emu(h));
        format!(
            "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"{apart}\" \
             distR=\"{apart}\" behindDoc=\"0\" relativeHeight=\"5\" simplePos=\"0\" locked=\"0\" \
             layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
             <wp:positionH relativeFrom=\"{}\"><wp:posOffset>{}</wp:posOffset></wp:positionH>\
             <wp:positionV relativeFrom=\"{}\"><wp:posOffset>{}</wp:posOffset></wp:positionV>\
             <wp:extent cx=\"{w}\" cy=\"{h}\"/>{}<wp:docPr id=\"9\" name=\"logo\"/>\
             <a:graphic><a:graphicData uri=\"s\"><wps:wsp><wps:spPr>\
             <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>\
             </wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>\
             </wp:anchor></w:drawing></w:r>",
            self.across.0,
            emu(self.across.1),
            self.down.0,
            emu(self.down.1),
            self.wrap,
        )
    }
}

pub(super) fn words(n: usize) -> String {
    let text = "a letter of the office to all its readers ".repeat(n);
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

pub(super) fn paragraph(props: &str, runs: &[String]) -> String {
    format!("<w:p><w:pPr>{props}</w:pPr>{}</w:p>", runs.concat())
}

pub(super) fn field(instruction: &str) -> String {
    format!(
        "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> {instruction} \
         </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>1</w:t>\
         </w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
    )
}

/// One row per item, one cell per string (its blocks); `width` pt a column.
fn table(width: i32, rows: &[&[String]]) -> String {
    let columns = rows[0].len();
    let grid = format!("<w:gridCol w:w=\"{}\"/>", width * 20).repeat(columns);
    let cell = |blocks: &String| {
        let props = format!("<w:tcW w:w=\"{}\" w:type=\"dxa\"/>", width * 20);
        format!("<w:tc><w:tcPr>{props}</w:tcPr>{blocks}</w:tc>")
    };
    let row = |cells: &&[String]| {
        let cells: String = cells.iter().map(cell).collect();
        format!("<w:tr>{cells}</w:tr>")
    };
    let rows: String = rows.iter().map(row).collect();
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblLayout w:type=\"fixed\"/>\
         </w:tblPr><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl>"
    )
}

pub(super) fn open(body: &str, header: &str, footer: &str) -> Engine {
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    let part = |tag: &str, content: &str| {
        let head = head.replace("w:document", tag);
        let content = if content.is_empty() {
            "<w:p/>"
        } else {
            content
        };
        format!("{head}{content}</{tag}>")
    };
    let body = format!(
        "{head}<w:body>{body}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId1\"/>\
         <w:footerReference w:type=\"default\" r:id=\"rId2\"/><w:pgSz w:w=\"12000\" w:h=\"16000\"/>\
         <w:pgMar w:top=\"1200\" w:right=\"1200\" w:bottom=\"1200\" w:left=\"1200\" \
         w:header=\"600\" w:footer=\"600\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let docx = docx_of(
        &body,
        &[
            ("word/header1.xml", part("w:hdr", header).as_bytes()),
            ("word/footer1.xml", part("w:ftr", footer).as_bytes()),
        ],
        &[
            ("rId1", &format!("{REL}/header"), "header1.xml"),
            ("rId2", &format!("{REL}/footer"), "footer1.xml"),
        ],
    );
    crate::tests::test_engine_with_doc(format_docx::read_docx(&docx).expect("read").document)
}

pub(super) fn pages_of(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert_eq!(info.degradations, [], "nothing is given up");
    pages
}

/// `[x0, y0, x1, y1]` on the page.
pub(super) type Rect = [f32; 4];

pub(super) fn lines_of(blocks: &[LayoutBlock], at: (f32, f32), out: &mut Vec<Rect>) {
    for block in blocks {
        let o = block.origin();
        let (x, y) = (at.0 + o.x, at.1 + o.y);
        match block {
            LayoutBlock::Paragraph(p) => out.extend(p.lines.iter().map(|l| {
                let (x, y) = (x + l.origin.x, y + l.origin.y);
                let ink = l.runs.iter().flat_map(|r| &r.glyphs);
                [
                    x,
                    y,
                    x + ink.map(|g| g.x_advance).sum::<f32>(),
                    y + l.height,
                ]
            })),
            LayoutBlock::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        let x = x + row.origin.x + cell.origin.x + cell.padding_left;
                        let y = y + row.origin.y + cell.origin.y + cell.padding_top;
                        lines_of(&cell.content, (x, y), out);
                    }
                }
            }
        }
    }
}

/// Every line of the page, its header's, its body's and its footer's.
pub(super) fn all_lines(page: &PageBox) -> Vec<Rect> {
    let mut out = Vec::new();
    let left = page.margins.left;
    if let Some(band) = &page.header {
        lines_of(&band.blocks, (left, page.header_band_top()), &mut out);
    }
    lines_of(&page.blocks, (left, page.margins.top), &mut out);
    if let Some(band) = &page.footer {
        lines_of(&band.blocks, (left, page.footer_band_top()), &mut out);
    }
    out
}

pub(super) fn rect_of(f: &layout::FloatBox) -> Rect {
    let (at, size) = f.painted_rect();
    [at.x, at.y, at.x + size.width, at.y + size.height]
}

/// The lines beside `object`, all of them clear of it.
#[track_caller]
fn beside(object: Rect, lines: &[Rect]) -> Vec<Rect> {
    let [x0, y0, x1, y1] = object;
    let level = lines.iter().filter(|l| l[1] < y1 - 0.1 && l[3] > y0 + 0.1);
    let level: Vec<Rect> = level.copied().collect();
    for l in &level {
        /* The space a line ends with hangs. */
        assert!(l[0] > x1 - 0.1 || l[2] < x0 + 4.0, "{l:?} over {object:?}");
    }
    level
}

fn first_table(page: &PageBox) -> &TableBox {
    let mut tables = page.blocks.iter().filter_map(LayoutBlock::as_table);
    tables.next().expect("a table")
}

#[test]
fn the_address_of_a_letterhead_stands_beside_its_logo() {
    /* Placed from the page and from its paragraph; and on the right, where
    Arabic begins. */
    for (props, across) in [
        ("", ("page", 60)),
        ("", ("column", 0)),
        ("<w:bidi/>", ("page", 440)),
        ("<w:bidi/>", ("column", 380)),
    ] {
        let logo = Object { across, ..LOGO };
        let header = paragraph(props, &[logo.run(), words(14)]);
        let e = open(&paragraph("", &[words(1)]), &header, "");
        let pages = pages_of(&e);
        let page = &pages[0];
        let object = rect_of(&page.floats[0]);
        assert_eq!(object[2] - object[0], 100.0);
        assert_eq!(object[1], 30.0, "the header begins there");
        let band = page.header.as_ref().expect("a header");
        let mut lines = Vec::new();
        lines_of(&band.blocks, (60.0, 30.0), &mut lines);
        let beside = beside(object, &lines);
        assert!(beside.len() >= 3 && lines.len() > beside.len(), "{lines:?}");
        for l in &beside {
            assert!(l[2] - l[0] <= TEXT_WIDTH - 110.0 + 4.0, "{l:?}");
            /* Right beside it, the distance the file asks for kept. */
            let gap = if props.is_empty() {
                l[0] - object[2]
            } else {
                object[0] - l[2]
            };
            assert!((-4.0..=10.5).contains(&gap), "{gap}");
        }
        /* Below it the lines have the whole width again. */
        let below = lines[beside.len()];
        assert!(below[2] - below[0] > TEXT_WIDTH - 60.0, "{below:?}");
        /* The body makes room for the longer header. */
        let bottom = lines.last().expect("lines")[3];
        assert!(page.body_top() >= bottom - 0.1 && bottom > 90.0);
    }
}

/// A footer's text moves up as it grows, and what is placed from the page
/// does not.
#[test]
fn a_footer_runs_around_its_logo() {
    let logo = Object {
        across: ("page", 60),
        down: ("page", 690),
        ..LOGO
    };
    let footer = paragraph("", &[logo.run(), words(9)]);
    let e = open(&paragraph("", &[words(1)]), "", &footer);
    let pages = pages_of(&e);
    let object = rect_of(&pages[0].floats[0]);
    assert_eq!(object, [60.0, 690.0, 160.0, 750.0]);
    let lines = all_lines(&pages[0]);
    assert!(beside(object, &lines).len() >= 3);
    let last = lines.last().expect("lines");
    assert!(last[1] > 745.0 && last[3] < 770.1, "{last:?}");
}

/// The page number of a header beside a logo: every page's header is laid
/// out again for it, around the logo.
#[test]
fn a_page_number_beside_the_logo_keeps_its_line() {
    let header = paragraph("", &[LOGO.run(), words(6), field("PAGE")]);
    let body = paragraph("", &[words(400)]);
    let pages = pages_of(&open(&body, &header, ""));
    assert!(pages.len() > 2);
    let first = &pages[0].header.as_ref().expect("a header").blocks;
    for page in &pages {
        let band = &page.header.as_ref().expect("a header").blocks;
        let mut lines = Vec::new();
        lines_of(band, (60.0, 30.0), &mut lines);
        assert!(beside(rect_of(&page.floats[0]), &lines).len() >= 3);
        assert_eq!(band[0].size().height, first[0].size().height);
    }
}

/// Issue #922 - a logo in the header stands on every page, and a letter typed
/// still costs its own pages.
#[test]
fn a_letter_under_a_logo_costs_its_pages() {
    use crate::picture_command_tests::send;
    let header = paragraph("", &[LOGO.run(), words(6), field("PAGE")]);
    let body = paragraph("", &[words(6)]).repeat(120);
    let mut e = open(&body, &header, "");
    e.lazy_layout.min_target_y = 1.0e9;
    let lay = |e: &mut Engine| {
        let target = e.band_target();
        e.ensure_layout_snapshot(e.scale(), true, target)
            .expect("a layout");
        crate::incremental_layout::tally()
    };
    let at = crate::bpos_top(60, 5);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    send(&mut e, Command::SetSelection { range, caret: at });
    for letter in ["a", "b"] {
        let before = lay(&mut e);
        let typed = Command::InsertText {
            at: None,
            text: letter.into(),
        };
        send(&mut e, typed);
        let after = lay(&mut e);
        let pages = after.pages - before.pages;
        let fresh = after.fresh_pages - before.fresh_pages;
        assert_eq!(after.lost, before.lost);
        assert!(
            pages > 9 && (1..=3).contains(&fresh),
            "{fresh} of {pages} pages"
        );
    }
}

/// The pages of `doc`, and how many paragraphs of headers and footers were laid
/// out for them. Without `cache` every one that is asked for is, as it was
/// before issue #1383. `times` layouts, the last one is answered.
fn with_bands_counted(doc: &DocumentTree, cache: bool, times: usize) -> (Vec<PageBox>, usize) {
    let e = crate::tests::test_engine_with_doc(doc.clone());
    if !cache {
        e.layout_cache.borrow_mut().bands =
            crate::paragraph_cache::ParagraphCache::with_limits(0, 1);
    }
    let mut last = (Vec::new(), 0);
    for _ in 0..times {
        BAND_PARAGRAPHS_SET.set(0);
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        last = (pages, BAND_PARAGRAPHS_SET.get());
    }
    last
}

fn assert_same_pages(a: &[PageBox], b: &[PageBox], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: pages");
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        assert!(
            crate::incremental_layout::same_page(a, b),
            "{what}: page {i}"
        );
    }
}

/// Issue #1383 — a page's letterhead is laid out once. Whoever lays out the
/// same pages again takes it out of the cache, its number and the text beside
/// the logo included.
#[test]
fn a_letterhead_is_laid_out_once() {
    let header = paragraph("", &[LOGO.run(), words(6), field("PAGE")]);
    let footer = paragraph("", &[words(1), field("NUMPAGES")]);
    let body = paragraph("", &[words(6)]).repeat(60);
    let doc = open(&body, &header, &footer).undo.current().clone();
    let (pages, anew) = with_bands_counted(&doc, true, 2);
    let (without, each_time) = with_bands_counted(&doc, false, 2);
    assert!(pages.len() > 4, "{} pages", pages.len());
    assert_same_pages(&pages, &without, "a letterhead");
    /* The header without and beside its logo, and the footer. */
    assert!(each_time >= 3 * pages.len(), "{each_time} without a cache");
    assert_eq!(anew, 0, "of {each_time}");
}

/// Issue #1383 — what the cache holds for a header or footer is what is laid
/// out: in sections of other widths, beside other logos, with the numbers and
/// titles of other pages in it. One layout alone asks for them again and again.
#[test]
fn headers_out_of_the_cache_are_the_ones_laid_out() {
    use crate::varied_documents::{Rng, With, varied_document};
    let with = With {
        bands: true,
        drawings: true,
        sections: true,
        fields: true,
        ..With::default()
    };
    let (mut anew, mut each_time) = (0, 0);
    for seed in 1..=8 {
        let doc = varied_document(&mut Rng::new(seed), 10, with);
        let (pages, kept) = with_bands_counted(&doc, true, 1);
        let (without, all) = with_bands_counted(&doc, false, 1);
        assert_same_pages(&pages, &without, &format!("seed {seed}"));
        anew += kept;
        each_time += all;
    }
    assert!(
        each_time > 60 && anew * 3 < each_time * 2,
        "{anew} of {each_time}"
    );
}

/// Issue #1383 — headers have a room of their own in the cache. However much
/// they hold, one for each page, the text of the body stays.
#[test]
fn headers_do_not_push_the_text_out_of_the_cache() {
    let header = paragraph("", &[LOGO.run(), words(6), field("PAGE")]);
    let text = |n: usize| words(6).replace("a letter", &format!("letter {n}"));
    let body: String = (0..60).map(|n| paragraph("", &[text(n)])).collect();
    let e = open(&body, &header, "");
    let pages = pages_of(&e).len();
    let cache = e.layout_cache.borrow();
    assert_eq!(cache.paragraphs.len(), 60, "the paragraphs of the body");
    assert!(pages > 4 && cache.bands.len() > pages, "{pages} pages");
    let all = cache.observed();
    assert_eq!(all.paragraph_entries, 60 + cache.bands.len() as u64);
}

/// Issue #1383 — the same words, equally wide, in the header and in the body.
/// Only the body is hyphenated: neither is given the lines of the other.
#[test]
fn a_header_is_not_given_the_hyphenated_lines_of_the_body() {
    let text = "administration of international responsibilities ".repeat(12);
    let run = format!(
        "<w:r><w:rPr><w:lang w:val=\"en-US\"/></w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>"
    );
    let same = paragraph("", &[run]);
    let mut doc = open(&same, &same, "").undo.current().clone();
    doc.settings.auto_hyphenation = true;
    let (pages, _) = with_bands_counted(&doc, true, 2);
    let (without, _) = with_bands_counted(&doc, false, 2);
    assert_same_pages(&pages, &without, "the same words twice");
    let in_a_word = |blocks: &[LayoutBlock]| {
        let LayoutBlock::Paragraph(p) = &blocks[0] else {
            panic!("a paragraph");
        };
        assert!(p.lines.len() > 3, "{} lines", p.lines.len());
        let starts = p.lines.iter().map(|l| l.source_start as usize);
        starts
            .filter(|at| *at > 0 && !text[..*at].ends_with(' '))
            .count()
    };
    let header = pages[0].header.as_ref().expect("a header");
    assert_eq!(in_a_word(&header.blocks), 0, "words broken in the header");
    assert!(in_a_word(&pages[0].blocks) > 0, "the body is hyphenated");
}

/// A header's object stands at one place of all its pages. Every pass of the
/// layout finds it there again while the text behind it settles page by page:
/// that is no object that swings.
#[test]
fn a_shape_of_the_header_is_not_held() {
    let shape = Object {
        size: (120, 150),
        down: ("page", 30),
        ..LOGO
    };
    let header = paragraph("", &[shape.run()]);
    let pages = pages_of(&open(&paragraph("", &[words(400)]), &header, ""));
    assert!(pages.len() > 4, "{} pages", pages.len());
    for page in &pages {
        let mut lines = Vec::new();
        lines_of(&page.blocks, (60.0, 60.0), &mut lines);
        beside(rect_of(&page.floats[0]), &lines);
    }
}

/// The text of the body runs around what a header holds, on every page, and
/// begins at its margin all the same (Word's reading view).
#[test]
fn the_body_runs_around_a_shape_of_the_header() {
    let shape = Object {
        size: (120, 150),
        down: ("page", 30),
        ..LOGO
    };
    let header = paragraph("", &[shape.run()]);
    let body = paragraph("", &[words(300)]);
    let pages = pages_of(&open(&body, &header, ""));
    assert!(pages.len() > 2);
    for page in &pages {
        assert_eq!(page.body_top(), 60.0);
        let object = rect_of(&page.floats[0]);
        assert_eq!(object, [60.0, 30.0, 180.0, 180.0]);
        let mut lines = Vec::new();
        lines_of(&page.blocks, (60.0, 60.0), &mut lines);
        assert_eq!(lines[0][1], 60.0);
        assert!(beside(object, &lines).len() >= 6);
    }
}

#[test]
fn the_text_of_a_cell_runs_around_its_picture_and_the_row_holds_it() {
    for (props, x) in [("", 0), ("", 129), ("<w:bidi/>", 129)] {
        let logo = Object {
            size: (100, 90),
            across: ("column", x),
            ..LOGO
        };
        let long = paragraph(props, &[logo.run(), words(5)]);
        let short = paragraph(props, &[logo.run(), words(1)]);
        let plain = paragraph("", &[words(1)]);
        let body = table(
            240,
            &[
                &[long, plain.clone()],
                &[short, plain.clone()],
                &[plain.clone(), plain.clone()],
            ],
        );
        let pages = pages_of(&open(&format!("{body}{plain}"), "", ""));
        let page = &pages[0];
        let rows = &first_table(page).rows;
        let lines = all_lines(page);
        assert_eq!(page.floats.len(), 2);
        for (float, row) in page.floats.iter().zip(rows) {
            let object = rect_of(float);
            let own: Vec<Rect> = lines.iter().copied().filter(|l| l[0] < 299.0).collect();
            assert!(beside(object, &own).len() >= 2, "{own:?}");
            let top = 60.0 + row.origin.y;
            let bottom = top + row.size.height;
            assert!(object[1] >= top && object[3] <= bottom + 0.1, "{object:?}");
        }
        /* The short text leaves the row as high as the picture. */
        assert!((rows[1].size.height - 90.0).abs() < 2.0);
        assert!(rows[0].size.height > 100.0);
    }
}

/// A letterhead is often a table: the logo in one of its cells, words beside
/// it there.
#[test]
fn a_letterhead_in_a_table_runs_around_the_logo_in_its_cell() {
    let cell = paragraph("", &[LOGO.run(), words(2)]);
    let other = paragraph("<w:jc w:val=\"end\"/>", &[words(1)]);
    let header = table(240, &[&[cell, other]]) + "<w:p/>";
    let pages = pages_of(&open(&paragraph("", &[words(1)]), &header, ""));
    let page = &pages[0];
    let object = rect_of(&page.floats[0]);
    let mut lines = Vec::new();
    let band = page.header.as_ref().expect("a header");
    lines_of(&band.blocks, (60.0, 30.0), &mut lines);
    lines.retain(|l| l[0] < 299.0);
    assert!(beside(object, &lines).len() >= 3);
    assert!(page.body_top() >= object[3], "the header holds its logo");
}

/// A row does not end a page in the middle of its picture.
#[test]
fn a_row_goes_to_the_next_page_with_its_picture() {
    let logo = Object {
        size: (100, 120),
        ..LOGO
    };
    let plain = paragraph("", &[words(1)]);
    let row = [paragraph("", &[logo.run(), words(1)]), plain.clone()];
    let filler = [plain.clone(), plain];
    let behind = |n: usize| {
        let mut rows: Vec<&[String]> = vec![&filler; n];
        rows.push(&row);
        pages_of(&open(&table(240, &rows), "", ""))
    };
    let mut moved = 0;
    for n in 18..30 {
        for page in behind(n) {
            for f in &page.floats {
                let object = rect_of(f);
                assert!(object[3] <= 740.1, "{n}: {object:?}");
                moved += usize::from(object[1] < 70.0);
            }
        }
    }
    assert!(moved > 0, "one of them had no room");
}

/// Issue #1283 — a strip of 34 pt beside the object stays empty, one of 80 pt
/// takes words, at every zoom.
#[test]
fn text_goes_beside_an_object_where_an_inch_is_left() {
    for (strip, taken) in [(34, false), (60, false), (90, true)] {
        let object = Object {
            size: (165, 60),
            across: ("column", 480 - 165 - strip),
            apart: 0,
            ..LOGO
        };
        let body = paragraph("", &[object.run(), words(12)]);
        let e = open(&body, "", "");
        for scale in [1.0_f32, 2.0] {
            let (pages, _, _, _) = e.build_pages(scale, false, None).expect("layout");
            let at = rect_of(&pages[0].floats[0]);
            let lines = all_lines(&pages[0]);
            let right = lines.iter().filter(|l| l[0] > at[2] - 1.0);
            assert_eq!(right.count() > 2, taken, "{strip} pt at {scale}");
            assert!(beside(at, &lines).len() > 3);
        }
    }
}

/// What a cell's text is cut by is kept with the table: the second layout is
/// the first one.
#[test]
fn a_kept_table_is_the_one_laid_out() {
    let cell = |n| paragraph("", &[LOGO.run(), words(n)]);
    let body = table(240, &[&[cell(4), cell(1)], &[cell(2), cell(3)]]);
    let e = open(&body, "", "");
    let first = pages_of(&e);
    assert_eq!(first, pages_of(&e));
    e.layout_cache.borrow_mut().clear();
    assert_eq!(first, pages_of(&e));
}
