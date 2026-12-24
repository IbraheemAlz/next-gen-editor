//! Issues #885 / #886 / #916 — a list's number from the file to the page:
//! where Word puts it, what stands behind it, how it looks and when it is not
//! there, in every place a list can be. The expected places are Word's
//! (`format_docx::test_fixtures::LIST_NUMBER_ITEMS`).

use super::super::story_tab_tests::{apply, engine_with};
use super::super::*;
use engine::numbering::{LvlAlign, LvlDef, LvlSuffix};
use format_docx::test_fixtures::{
    LIST_LOOK_TEXTS, LIST_NUMBER_ITEMS, LIST_NUMBER_TEXT, LIST_STYLE_LINK_ITEMS, list_numbers_docx,
    list_style_link_docx, lists_and_headings_docx,
};
use layout::MarkerBox;

fn read(docx: &[u8]) -> DocumentTree {
    format_docx::read_docx(docx)
        .expect("the fixture reads")
        .document
}

fn pages_of(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// Every paragraph box the pages paint: body, cells, bands, notes, boxes.
fn paragraphs(pages: &[PageBox]) -> Vec<&ParagraphBox> {
    let mut out: Vec<&ParagraphBox> = Vec::new();
    for page in pages {
        layout::boxes::for_each_paragraph_in_blocks(&page.blocks, &mut |p| out.push(p));
        for band in [&page.header, &page.footer].into_iter().flatten() {
            band.for_each_paragraph(&mut |p| out.push(p));
        }
        for notes in [&page.footnotes, &page.endnotes] {
            notes.for_each_paragraph(&mut |p| out.push(p));
        }
        for text_box in page.floats.iter().filter_map(|f| f.text_box.as_deref()) {
            layout::boxes::for_each_paragraph_in_blocks(&text_box.blocks, &mut |p| out.push(p));
        }
    }
    out
}

fn body(pages: &[PageBox]) -> Vec<&ParagraphBox> {
    pages
        .iter()
        .flat_map(|p| p.blocks.iter().filter_map(LayoutBlock::as_paragraph))
        .collect()
}

/// Colour, size, weight, slant and underline of the number.
fn look(marker: &MarkerBox) -> ([u8; 4], f32, bool, bool, bool) {
    let a = &marker.line.runs.first().expect("a shaped number").attrs;
    let underlined = a.underline != engine::UnderlineStyle::None;
    (a.color, a.px_size, a.faux_bold, a.faux_italic, underlined)
}

/// `(start, end)` of a line from the leading edge of its paragraph.
fn extent(p: &ParagraphBox, line: &LineBox) -> (f32, f32) {
    let (left, right) = (line.origin.x, line.origin.x + line.width);
    match p.direction {
        ShapingDirection::Ltr => (left, right),
        ShapingDirection::Rtl => (p.size.width - right, p.size.width - left),
    }
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const GREEN: [u8; 4] = [0x00, 0xB0, 0x50, 255];
const RED: [u8; 4] = [0xC0, 0x00, 0x00, 255];

/// Issue #885 — every number stands where Word puts it, its text behind the
/// tab, the space or nothing, and the lines below at the indent.
#[test]
fn numbers_and_their_text_stand_where_word_puts_them() {
    let e = engine_with(read(&list_numbers_docx()));
    let pages = pages_of(&e);
    let boxes = body(&pages);
    let mut fragments = boxes.iter().peekable();
    for (i, item) in LIST_NUMBER_ITEMS.iter().enumerate() {
        let p = fragments.next().expect("an item");
        let shown = p.marker.as_ref().expect("a number");
        assert_eq!(shown.text, item.marker, "item {i}");
        let (start, end) = extent(p, &shown.line);
        let doc = e.undo.current();
        let model = doc.nth_paragraph(i as u32).expect("the item's paragraph");
        let level = doc.numbering.level_of(model).expect("its level");
        let stands_at = match level.align {
            LvlAlign::Start => start,
            LvlAlign::Center => (start + end) / 2.0,
            LvlAlign::End => end,
        };
        /* A right-to-left line that fills its room to half a point ends at
        the far margin, and the number goes with it. */
        let near = |a: f32, b: f32| {
            let slack = if item.ppr.is_empty() { 0.05 } else { 0.5 };
            (a - b).abs() < slack
        };
        assert!(
            near(stands_at, item.number_at),
            "item {i}, {}: stands at {stands_at}, Word: {}",
            item.marker,
            item.number_at
        );
        let text = extent(p, &p.lines[0]).0;
        let expected = item.text_at.unwrap_or(match level.suffix {
            LvlSuffix::Space => end + 2.78,
            _ => end,
        });
        assert!(
            near(text, expected),
            "item {i}, {}: its text starts at {text}, Word: {expected}",
            item.marker
        );
        let indent = model.shown_indent().start_twips as f32 / 20.0;
        let second = extent(p, &p.lines[1]).0;
        assert!(near(second, indent), "item {i}: line 2 at {second}");
        assert!(LIST_NUMBER_TEXT.len() > 100 && p.lines.len() > 1);
    }
}

/// Issues #886 / #916 — the number has the look of the paragraph mark, the
/// level's own above it; the mark's underline stays with the text; a hidden
/// mark or level hides the number, which counts all the same.
#[test]
fn a_number_looks_like_its_mark_and_its_level() {
    let e = engine_with(read(&list_numbers_docx()));
    let pages = pages_of(&e);
    let boxes = body(&pages);
    let at = |text: &str| {
        let doc = e.undo.current();
        let index = (0..)
            .map_while(|i| doc.nth_paragraph(i))
            .position(|p| p.text == text)
            .expect("the text");
        *boxes
            .iter()
            .rev()
            .nth(doc.blocks.len() - 1 - index)
            .expect("its box")
    };
    let shown = |text: &str| {
        let marker = at(text).marker.as_ref();
        marker.map(|m| (m.text.as_str(), look(m)))
    };
    let small = 10.0;
    let expected = [
        Some(("1.", (RED, 14.0, true, false, false))),
        Some(("2.", (RED, 14.0, true, true, false))),
        Some(("1.", (BLACK, small, false, false, false))),
        Some(("2.", (GREEN, small, false, true, false))),
        Some(("3.", (BLACK, small, false, false, false))),
        None,
        Some(("5.", (BLACK, small, false, false, false))),
        None,
        None,
    ];
    for (text, expected) in LIST_LOOK_TEXTS.iter().zip(expected) {
        assert_eq!(shown(text), expected, "{text}");
    }
    /* The words keep their own look, whatever the number's is. */
    let words = &at("green italic mark").lines[0].runs[0].attrs;
    assert_eq!((words.color, words.faux_italic), (BLACK, false));
    /* The line reaches as high as the bigger of the two, and as far down as
    its text (`layout::line_pitch`). */
    let (tall, plain) = (&at("plain mark").lines[0], &at("a plain number").lines[0]);
    let ratio = tall.baseline / plain.baseline;
    assert!((ratio - 1.4).abs() < 0.02, "14 pt beside 10 pt: {ratio}");
    let below = |line: &layout::LineBox| line.height - line.baseline;
    assert!((below(tall) - below(plain)).abs() < 0.01);
    /* Without its number a paragraph is one that hangs: its first line
    starts out in the gutter. */
    let hidden = at("a hidden mark");
    assert_eq!(extent(hidden, &hidden.lines[0]).0, 18.0);
}

/// Issue #887 — a list made with a Word list style has its number, its place
/// and its look from the style's definition, before and after an edit.
#[test]
fn a_list_in_a_list_style_shows_the_styles_numbers() {
    let mut e = engine_with(read(&list_style_link_docx()));
    let expected = LIST_STYLE_LINK_ITEMS.map(|(_, _, marker)| marker.map(String::from));
    let shown = |e: &Engine| -> Vec<Option<String>> {
        let pages = pages_of(e);
        let markers = body(&pages).into_iter().map(|p| p.marker.as_ref());
        markers.map(|m| m.map(|m| m.text.clone())).collect()
    };
    assert_eq!(shown(&e), expected);
    let pages = pages_of(&e);
    let section = body(&pages)[1].marker.clone().expect("a number");
    assert_eq!(look(&section), (RED, 10.0, true, false, false));

    /* Enter at the start of the first item: an "Article I." of its own. */
    apply(&mut e, Command::SplitParagraph { at: None });
    let mut after = shown(&e);
    assert_eq!(after.len(), expected.len() + 1);
    after.truncate(6);
    let after: Vec<&str> = after.iter().flatten().map(String::as_str).collect();
    assert_eq!(
        after,
        [
            "Article I.",
            "Article II.",
            "Section 2.01",
            "Section 2.02",
            "Article III.",
            "Article I."
        ]
    );
}

/// Issue #916 — whoever tells the numbers gives the ones the page shows: the
/// screen reader's mirror, the plain-text file and a tagged PDF.
#[test]
fn a_hidden_number_is_nowhere() {
    let e = engine_with(read(&list_numbers_docx()));
    let doc = e.undo.current();
    let hidden = "a hidden mark";
    let nodes = e.build_a11y_nodes();
    let lists: Vec<Option<String>> = nodes
        .iter()
        .filter_map(|n| match n {
            A11yNode::Paragraph(p) => Some(p.list.as_ref().map(|l| l.marker.clone())),
            _ => None,
        })
        .skip(LIST_NUMBER_ITEMS.len())
        .collect();
    let some = |s: &str| Some(s.to_string());
    let numbers = [
        some("1."),
        some("2."),
        some("1."),
        some("2."),
        some("3."),
        None,
        some("5."),
        None,
        None,
    ];
    assert_eq!(lists, numbers);
    let text = doc.to_plain_text_file();
    assert!(text.contains("\n3.\tan underlined mark\n"), "{text}");
    assert!(text.contains(&format!("\n{hidden}\n5.\tthe number after it\n")));
    assert!(text.ends_with("\na hidden level\na hidden level again"));
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Ua1) else {
        panic!("no PDF");
    };
    let pdf = format_pdf::test_support::extracted_text(&bytes).concat();
    let tail = "\na hidden mark\n5.the number after it\na hidden level\na hidden level again\n";
    assert!(pdf.ends_with(tail), "{pdf}");
}

/// Issue #886 — "the numbers follow": Select All and another size changes the
/// numbers with the text, and so does a colour; one Undo takes both back.
#[test]
fn numbers_follow_when_the_whole_list_is_formatted() {
    let mut doc = DocumentTree::from_paragraphs(["one", "two", "three"].map(String::from));
    doc = doc.toggle_list_on_range(
        engine::LogicalPos::new(engine::BlockPath::top(0), 0),
        engine::LogicalPos::new(engine::BlockPath::top(2), 0),
        engine::numbering::ListSynthesisKind::Number,
    );
    let mut e = engine_with(doc);
    let numbers = |e: &Engine| -> Vec<([u8; 4], f32, bool, bool, bool)> {
        let pages = pages_of(e);
        let boxes = body(&pages);
        boxes
            .iter()
            .map(|p| look(p.marker.as_ref().expect("a number")))
            .collect()
    };
    assert_eq!(numbers(&e), [(BLACK, 16.0, false, false, false); 3]);
    apply(&mut e, Command::SelectAll);
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: bridge::TextAttrsPatch {
                font_size: Some(10.0),
                bold: Some(true),
                ..Default::default()
            },
        },
    );
    assert_eq!(numbers(&e), [(BLACK, 10.0, true, false, false); 3]);
    apply(&mut e, Command::Undo);
    assert_eq!(numbers(&e), [(BLACK, 16.0, false, false, false); 3]);
}

/// Every place a list can stand in paints its numbers alike: the body, a
/// table cell, a header, a footnote, a text box.
#[test]
fn numbers_look_the_same_in_every_story() {
    let mut doc = read(&lists_and_headings_docx());
    let paint = |level: &mut LvlDef| {
        level.marker_style = Some(Box::new(engine::SpanStyle {
            color: Some(GREEN),
            font_size: Some(20.0),
            font_size_cs: Some(20.0),
            ..Default::default()
        }));
    };
    doc.numbering_mut().levels_mut().for_each(paint);
    let e = engine_with(doc);
    let pages = pages_of(&e);
    let mut seen = Vec::new();
    for p in paragraphs(&pages) {
        if let Some(m) = &p.marker {
            let (color, size, ..) = look(m);
            assert_eq!((color, size), (GREEN, 20.0), "{}", m.text);
            seen.push(m.text.clone());
        }
    }
    /* 7 body items and the heading, two in the cell, the last three of the
    body, two in the text box, one in the header and one in the note. */
    assert!(seen.len() >= 15, "{seen:?}");
    assert!(pages[0].header.is_some() && !pages[0].footnotes.entries.is_empty());
}

/// Issue #885 — a number that leaves its text no room stands alone on its
/// line. That line holds no text: the caret, a click on it, the arrow keys
/// and Home stand where the text begins, on the line below.
#[test]
fn a_number_alone_on_its_line_is_no_stop_for_the_caret() {
    let numbering = format_docx::test_fixtures::list_numbers_numbering_xml().replace(
        "w:left=\"1000\" w:hanging=\"200\"",
        "w:left=\"8000\" w:hanging=\"200\"",
    );
    let plain = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
    let body = format!(
        "{}<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"10\"/></w:numPr></w:pPr>\
         <w:r><w:t>one two</w:t></w:r></w:p>{}",
        plain("above"),
        plain("below"),
    );
    let docx = format_docx::test_fixtures::list_document(&body, &numbering);
    let mut e = engine_with(read(&docx));
    let pages = pages_of(&e);
    let item = body_box(&pages, 1);
    let (number, text) = (&item.lines[0], &item.lines[1]);
    assert!(number.runs.is_empty() && !text.runs.is_empty());
    assert_eq!((number.source_start, text.source_start), (0, 0));
    let shown = item.marker.as_ref().expect("the number");
    assert_eq!(shown.text, "Chapter LXXXVIII:");
    let top = |e: &mut Engine, pos: BridgeLogicalPos| {
        let evt = apply(
            e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: pos.clone(),
                    end: pos.clone(),
                },
                caret: pos,
            },
        );
        caret(&evt)
    };
    let text_top = pages[0].margins.top + item.origin.y + text.origin.y;
    let (_, at_start) = top(&mut e, bpos_top(1, 0));
    assert!(at_start.y >= text_top - 0.5, "{} < {text_top}", at_start.y);
    /* A click on the number goes to the text below it. */
    let evt = apply(
        &mut e,
        Command::PlaceCaretAtPoint {
            page: 0,
            at: bridge::Point {
                x: pages[0].margins.left + 385.0,
                y: pages[0].margins.top + item.origin.y + number.origin.y + number.height / 2.0,
            },
        },
    );
    assert_eq!(caret(&evt), (bpos_top(1, 0), at_start));
    /* Down from the line above, and Up from the text itself. */
    top(&mut e, bpos_top(0, 0));
    let mut walked = Vec::new();
    for direction in [
        MoveDirection::Down,
        MoveDirection::Down,
        MoveDirection::Up,
        MoveDirection::Up,
    ] {
        let evt = apply(
            &mut e,
            Command::MoveCaret {
                direction,
                extend: false,
            },
        );
        walked.push(caret(&evt).0);
    }
    let block = |i: u32| bpos_top(i, 0);
    assert_eq!(walked, [block(1), block(2), block(1), block(0)]);
}

fn body_box(pages: &[PageBox], index: usize) -> &ParagraphBox {
    body(pages)[index]
}

/// Where a reply says the caret is.
fn caret(evt: &Event) -> (BridgeLogicalPos, BridgeRect) {
    match evt {
        Event::SelectionChanged { range, caret, .. } => (range.end.clone(), *caret),
        other => panic!("expected SelectionChanged, got {other:?}"),
    }
}

fn paragraph_xml(num_id: u32, text: &str) -> String {
    format!(
        "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{num_id}\"/></w:numPr></w:pPr>\
         <w:r><w:t>{text}</w:t></w:r></w:p>"
    )
}

/// A document of `body` over the lists of [`list_numbers_docx`].
fn numbered(body: &str) -> DocumentTree {
    let numbering = format_docx::test_fixtures::list_numbers_numbering_xml();
    read(&format_docx::test_fixtures::list_document(body, &numbering))
}

/// A two-column table, the first column as wide as its content asks: `cell`.
fn autofit_table(cell: &str) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"900\"/><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>\
         <w:tc><w:tcPr><w:tcW w:w=\"0\" w:type=\"auto\"/></w:tcPr>{cell}</w:tc>\
         <w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>\
         <w:p><w:r><w:t>beside</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
         <w:p><w:r><w:t>end</w:t></w:r></w:p>"
    )
}

/// Issue #885 — a column that follows its content is as wide as its longest
/// item with the number in front of it: nothing wraps because the number
/// pushed the text to the next stop, and a column of bare numbers holds them.
#[test]
fn a_column_makes_room_for_its_numbers() {
    let widths = |cell: &str| -> (f32, Vec<usize>) {
        let e = engine_with(numbered(&autofit_table(cell)));
        let pages = pages_of(&e);
        let LayoutBlock::Table(t) = &pages[0].blocks[0] else {
            panic!("a table");
        };
        let cell = &t.rows[0].cells[0];
        let paragraphs = cell.content.iter().filter_map(LayoutBlock::as_paragraph);
        let lines = paragraphs.map(|p| p.lines.len()).collect();
        (cell.size.width, lines)
    };
    /* List 2 begins at 99: `100.` takes its text from 36 to 72 pt. */
    let item = |t| paragraph_xml(2, t);
    let (narrow, lines) = widths(&item("some words"));
    assert_eq!(lines, [1]);
    let (wide, lines) = widths(&format!("{}{}", item("some words"), item("some words")));
    assert_eq!(lines, [1, 1]);
    assert!((wide - narrow - 36.0).abs() < 0.1, "{narrow} -> {wide}");
    /* Two empty items: `100.` stands from 18 to 37.5 pt. */
    let (bare, lines) = widths(&format!("{}{}", item(""), item("")));
    assert_eq!(lines, [1, 1]);
    assert!(bare > 37.0, "{bare}");
    /* A right-aligned number stands in front of its place: no more room. */
    let right = |n| widths(&paragraph_xml(n, "some words")).0;
    assert!((right(6) - right(12)).abs() < 0.1);
}

/// Everything a level says about its numbers is an input of both layout
/// caches: a warm engine paints what a cold one does.
#[test]
fn a_change_of_the_level_is_laid_out_again() {
    let body = format!(
        "{}{}{}",
        paragraph_xml(12, "in the body"),
        autofit_table(&paragraph_xml(12, "in a cell")),
        paragraph_xml(12, "the third")
    );
    let doc = numbered(&body);
    let mut warm = engine_with(doc.clone());
    let painted = |e: &Engine| format!("{:?}", pages_of(e));
    let mut last = painted(&warm);
    let changes: [fn(&mut LvlDef); 7] = [
        |l| l.suffix = LvlSuffix::Space,
        |l| l.suffix = LvlSuffix::Nothing,
        |l| l.align = LvlAlign::End,
        |l| {
            l.marker_style = Some(Box::new(engine::SpanStyle {
                color: Some(RED),
                ..Default::default()
            }));
        },
        |l| {
            l.marker_style = Some(Box::new(engine::SpanStyle {
                font_size: Some(20.0),
                ..Default::default()
            }));
        },
        |l| {
            l.suffix = LvlSuffix::Tab;
            l.tab_stops = vec![engine::TabStop {
                position_pt: 30.0,
                kind: engine::TabKind::Left,
                leader: engine::TabLeader::None,
            }];
        },
        |l| {
            l.marker_style = Some(Box::new(engine::SpanStyle {
                vanish: Some(true),
                ..Default::default()
            }));
        },
    ];
    let mut doc = doc;
    for (i, change) in changes.into_iter().enumerate() {
        let level = |doc: &DocumentTree| doc.numbering.level_for(12, 0).cloned();
        let was = level(&doc).expect("the level");
        doc.numbering_mut()
            .levels_mut()
            .filter(|l| **l == was)
            .for_each(change);
        assert_ne!(level(&doc), Some(was), "change {i}");
        warm.undo.push(doc.clone());
        let now = painted(&warm);
        assert_ne!(now, last, "change {i} shows");
        assert!(
            now == painted(&engine_with(doc.clone())),
            "change {i} from the cache"
        );
        last = now;
    }
}

/// Issue #886 — the number keeps its look and its place while an input
/// method composes in its item.
#[test]
fn a_number_stands_still_during_a_composition() {
    let mut e = engine_with(read(&list_numbers_docx()));
    let place = |e: &Engine, at: usize| {
        let pages = pages_of(e);
        let p = body_box(&pages, at);
        let m = p.marker.as_ref().expect("a number");
        (m.text.clone(), look(m), m.line.origin, p.lines[0].origin)
    };
    /* `100.`, whose text stands behind the next stop. */
    let before = place(&e, 3);
    let at = Some(bpos_top(3, 0));
    apply(&mut e, Command::BeginComposition { at });
    apply(
        &mut e,
        Command::UpdateComposition {
            text: "abc".into(),
            target_range: None,
        },
    );
    assert!(e.composition.is_some());
    assert_eq!(place(&e, 3), before);
}
