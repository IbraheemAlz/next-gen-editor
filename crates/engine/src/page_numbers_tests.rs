use super::*;
use crate::{
    BodyFragment, BodyPassthrough, BorderStroke, BorderStyle, FloatAnchor, LineHeight,
    PageGeometry, PageNumFormat, SectionProps, TabKind, TableCell, TableRow, TextBoxStory,
};

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// `Page {PAGE} of {NUMPAGES}`: text with its fields written into it.
fn line(spelled: &str) -> Paragraph {
    let mut p = Paragraph::default();
    let mut rest = spelled;
    while let Some((before, field)) = rest.split_once('{') {
        let (code, after) = field.split_once('}').expect("a field ends");
        p.text.push_str(before);
        let start = p.text.len() as u32;
        p.text.push('7');
        p.fields.push(Field {
            start,
            end: start + 1,
            instruction: code.into(),
            span: None,
            source: None,
        });
        rest = after;
    }
    p.text.push_str(rest);
    p
}

/// A paragraph spelled the way [`line`] reads it.
fn spelled(p: &Paragraph) -> String {
    let mut out = p.text.clone();
    for f in p.fields.iter().rev() {
        out.replace_range(
            f.start as usize..f.end as usize,
            &format!("{{{}}}", f.instruction),
        );
    }
    out
}

fn band(lines: &[&str]) -> Vec<Block> {
    lines.iter().map(|l| Block::Paragraph(line(l))).collect()
}

fn cell(blocks: Vec<Block>) -> TableCell {
    TableCell {
        blocks,
        ..Default::default()
    }
}

/// A table of one row.
fn table(cells: &[&[&str]]) -> Block {
    Block::Table(Table {
        grid: vec![3120; cells.len()],
        rows: vec![TableRow {
            cells: cells.iter().map(|c| cell(band(c))).collect(),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

/// Every paragraph of a header or footer, the cells of a table in brackets.
fn shown(blocks: &[Block]) -> Vec<String> {
    blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => spelled(p),
            Block::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                let cells: Vec<String> = cells.map(|c| shown(&c.blocks).join("/")).collect();
                format!("[{}]", cells.join("|"))
            }
        })
        .collect()
}

/// A document of one section with this header.
fn with_header(blocks: Vec<Block>) -> DocumentTree {
    DocumentTree::from_text("body")
        .with_updated_header_part("h", blocks)
        .set_section_hf_default_ref_at(at(0, 0), true, "h")
}

/// `n` sections of one paragraph each.
fn sections(n: u32) -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs((0..n).map(|i| format!("section {i}")));
    for i in 0..n - 1 {
        let ends = |p: &mut Paragraph| p.section_end = Some(Box::new(SectionProps::default()));
        mutate_paragraph_in_top(&mut doc.blocks, &BlockPath::top(i), ends).expect("a paragraph");
    }
    doc
}

fn number(header: bool, place: NumberPlace) -> NewPageNumber {
    NewPageNumber {
        header,
        place,
        with_count: false,
        role: HeaderFooterRole::Default,
        rtl: false,
    }
}

const TOP_LEFT: NewPageNumber = NewPageNumber {
    header: true,
    place: NumberPlace::Left,
    with_count: false,
    role: HeaderFooterRole::Default,
    rtl: false,
};

fn insert(doc: &DocumentTree, new: &NewPageNumber) -> DocumentTree {
    doc.try_insert_page_numbers(new, None, None)
        .expect("a number")
}

/// What the pages of `role` show in the header and in the footer of each
/// section.
fn pages(doc: &DocumentTree, role: HeaderFooterRole) -> Vec<(Vec<String>, Vec<String>)> {
    let refs = resolve_hf_inheritance(&doc.effective_sections());
    refs.iter()
        .map(|(h, f)| {
            let of = |rid: Option<&str>, parts: &crate::Parts<String, Vec<Block>>| {
                rid.map(|r| shown(&parts[r])).unwrap_or_default()
            };
            (
                of(h.resolve(role), &doc.headers),
                of(f.resolve(role), &doc.footers),
            )
        })
        .collect()
}

/// The header of a one-section document after "Remove page numbers".
fn removed(blocks: Vec<Block>) -> Option<Vec<String>> {
    let doc = with_header(blocks).try_remove_page_numbers(None, None)?;
    assert!(!doc.has_page_numbers_in(&doc.effective_sections()));
    assert!(doc.try_remove_page_numbers(None, None).is_none());
    Some(shown(&doc.headers["h"]))
}

#[test]
fn a_document_without_a_footer_gets_one_with_the_number() {
    let doc = insert(
        &DocumentTree::from_text("body"),
        &number(false, NumberPlace::Center),
    );
    let [(header, footer)] = pages(&doc, HeaderFooterRole::Default).try_into().unwrap();
    assert_eq!((header, footer), (vec![], vec!["{PAGE}".to_owned()]));
    let part = doc.footers.keys().next().expect("a part").clone();
    assert!(doc.hf_dirty.footers.contains(&part), "the save writes it");
    assert_eq!(doc.body_section.footer_refs.default, Some(part.clone()));

    let p = doc.footers[&part][0].as_paragraph().expect("a line");
    assert_eq!(p.style_id.as_deref(), Some("Footer"));
    assert_eq!(p.direct_overrides.alignment, Some(Alignment::Center));
    assert_eq!(p.direct_overrides.direction, Some(TextDirection::Ltr));
    assert!(p.dirty);
}

#[test]
fn the_header_and_footer_styles_are_words() {
    let doc = insert(&DocumentTree::from_text("body"), &TOP_LEFT);
    let style = &doc.styles["Header"];
    assert_eq!((style.name.as_str(), style.next.clone()), ("header", None));
    assert_eq!(style.based_on.as_deref(), Some("Normal"));
    assert_eq!(
        style.para.line_height,
        Some(LineHeight::Auto { twips: 240 })
    );
    assert!(style.gallery.unhide_when_used && !style.gallery.q_format);
    assert!(doc.styles_dirty);
}

/// The middle and the end of the text, on the paper the document has. The
/// margins of this document and a page on its side change nothing, as in Word.
#[test]
fn the_tab_stops_of_a_new_header_fit_the_paper() {
    let narrow = PageGeometry::from_twips(11906, 16838, 720, 720, 720, 720, 720, 720);
    let on_its_side = PageGeometry::from_twips(16838, 11906, 1440, 1440, 1440, 1440, 720, 720);
    let label = PageGeometry::from_twips(2880, 1440, 0, 0, 0, 0, 0, 0);
    for (page, twips) in [
        (PageGeometry::a4(), [4513, 9026]),
        (PageGeometry::letter(), [4680, 9360]),
        (narrow, [4513, 9026]),
        (on_its_side, [4513, 9026]),
        (label, [1440, 2880]),
    ] {
        let mut doc = DocumentTree::from_text("body");
        doc.body_section.geometry = page;
        for id in ["Header", "Footer"] {
            let (doc, _) = doc.with_style_for(id);
            let stops = doc.styles[id].para.tab_stops.iter();
            let stops = stops.map(|t| ((t.position_pt * 20.0).round() as i32, t.kind));
            let expected = [(twips[0], TabKind::Center), (twips[1], TabKind::Right)];
            assert_eq!(stops.collect::<Vec<_>>(), expected, "{id} on {page:?}");
        }
    }
}

#[test]
fn each_place_has_its_alignment_in_both_directions() {
    use NumberPlace::{Center, Left, Right};
    for (place, rtl, expected) in [
        (Left, false, Alignment::Start),
        (Center, false, Alignment::Center),
        (Right, false, Alignment::End),
        (Left, true, Alignment::End),
        (Center, true, Alignment::Center),
        (Right, true, Alignment::Start),
    ] {
        let new = NewPageNumber {
            rtl,
            ..number(true, place)
        };
        let doc = insert(&DocumentTree::from_text("body"), &new);
        let p = doc.headers.values().next().unwrap()[0]
            .as_paragraph()
            .unwrap();
        assert_eq!(p.props.alignment, Some(expected), "{place:?} {rtl}");
        let direction = if rtl {
            TextDirection::Rtl
        } else {
            TextDirection::Ltr
        };
        assert_eq!(p.props.direction, Some(direction), "{place:?} {rtl}");
    }
}

#[test]
fn a_page_count_reads_in_the_language_of_the_line() {
    let counted = |rtl: bool, lang: Option<&str>| {
        let mut doc = DocumentTree::from_text("body");
        if let Some(tag) = lang {
            doc.style_run_defaults.lang = Some(Box::new(crate::Lang {
                bidi: Some(tag.into()),
                ..Default::default()
            }));
        }
        let new = NewPageNumber {
            with_count: true,
            rtl,
            ..TOP_LEFT
        };
        let doc = insert(&doc, &new);
        shown(doc.headers.values().next().unwrap())[0].clone()
    };
    assert_eq!(counted(false, None), "{PAGE} of {NUMPAGES}");
    assert_eq!(counted(true, None), "{PAGE} من {NUMPAGES}");
    assert_eq!(counted(true, Some("ar-SA")), "{PAGE} من {NUMPAGES}");
    assert_eq!(counted(true, Some("he-IL")), "{PAGE} מתוך {NUMPAGES}");
    assert_eq!(counted(true, Some("fa-IR")), "{PAGE} از {NUMPAGES}");
    assert_eq!(counted(false, Some("ar-SA")), "{PAGE} of {NUMPAGES}");
}

#[test]
fn a_number_stands_above_the_text_that_is_there() {
    let doc = insert(&with_header(band(&["Report", "2026"])), &TOP_LEFT);
    assert_eq!(shown(&doc.headers["h"]), ["{PAGE}", "Report", "2026"]);
    /* In the place of an empty line it begins with. */
    let doc = insert(&with_header(band(&["", "Report"])), &TOP_LEFT);
    assert_eq!(shown(&doc.headers["h"]), ["{PAGE}", "Report"]);
    /* And of the three empty cells Word sets up in a new header. */
    let word = vec![table(&[&[""], &[""], &[""]]), Block::Paragraph(line(""))];
    let doc = insert(&with_header(word), &TOP_LEFT);
    assert_eq!(shown(&doc.headers["h"]), ["{PAGE}"]);
    let letterhead = vec![table(&[&["Acme"], &["", "x"]]), Block::Paragraph(line(""))];
    let doc = insert(&with_header(letterhead), &TOP_LEFT);
    assert_eq!(shown(&doc.headers["h"]), ["{PAGE}", "[Acme|/x]", ""]);
}

#[test]
fn another_place_or_a_count_replaces_the_number() {
    let first = insert(&with_header(band(&["Report"])), &TOP_LEFT);
    let counted = NewPageNumber {
        with_count: true,
        ..TOP_LEFT
    };
    let second = insert(&first, &counted);
    let shows = shown(&second.headers["h"]);
    assert_eq!(shows, ["{PAGE} of {NUMPAGES}", "Report"]);
    let third = insert(&second, &number(true, NumberPlace::Right));
    assert_eq!(shown(&third.headers["h"]), ["{PAGE}", "Report"]);
    let p = third.headers["h"][0].as_paragraph().unwrap();
    assert_eq!(p.props.alignment, Some(Alignment::End));
    /* The footer has a number of its own. */
    let both = insert(&third, &number(false, NumberPlace::Center));
    let [(header, footer)] = pages(&both, HeaderFooterRole::Default).try_into().unwrap();
    assert_eq!(header, ["{PAGE}", "Report"]);
    assert_eq!(footer, ["{PAGE}"]);
}

#[test]
fn the_same_number_again_changes_nothing() {
    let doc = insert(&with_header(band(&["Report"])), &TOP_LEFT);
    assert!(doc.try_insert_page_numbers(&TOP_LEFT, None, None).is_none());
    /* Nor does it take the look the user gave it. */
    let mut bold = doc.clone();
    let mut blocks = bold.headers["h"].clone();
    let p = blocks[0].as_paragraph_mut().unwrap();
    p.spans.push(crate::StyleRun {
        start: 0,
        end: 1,
        style: crate::SpanStyle {
            bold: Some(true),
            ..Default::default()
        },
    });
    bold = bold.with_updated_header_part("h", blocks);
    assert!(
        bold.try_insert_page_numbers(&TOP_LEFT, None, None)
            .is_none()
    );
    /* A second one further down is not the same. */
    let mut blocks = doc.headers["h"].clone();
    blocks.push(Block::Paragraph(line("Page {PAGE}")));
    let twice = doc.with_updated_header_part("h", blocks);
    let once = insert(&twice, &TOP_LEFT);
    assert_eq!(shown(&once.headers["h"]), ["{PAGE}", "Report"]);
}

#[test]
fn every_section_gets_the_number_once() {
    /* Three sections, the second with a header of its own. */
    let doc = sections(3)
        .with_updated_header_part("a", band(&["A"]))
        .set_section_hf_default_ref_at(at(0, 0), true, "a")
        .with_updated_header_part("b", band(&["B"]))
        .set_section_hf_default_ref_at(at(1, 0), true, "b");
    let doc = insert(&doc, &TOP_LEFT);
    let headers: Vec<_> = pages(&doc, HeaderFooterRole::Default)
        .into_iter()
        .map(|(h, _)| h)
        .collect();
    assert_eq!(headers, [["{PAGE}", "A"], ["{PAGE}", "B"], ["{PAGE}", "B"]]);
    /* No footer anywhere: one part, which the later sections share. */
    let doc = insert(&doc, &number(false, NumberPlace::Right));
    assert_eq!(doc.footers.len(), 1);
    let footers = pages(&doc, HeaderFooterRole::Default);
    assert!(footers.iter().all(|(_, f)| f == &["{PAGE}"]), "{footers:?}");
}

#[test]
fn a_section_whose_header_begins_later_leaves_the_first_one_a_part() {
    let doc = sections(2)
        .with_updated_header_part("b", band(&["B"]))
        .set_section_hf_default_ref_at(at(1, 0), true, "b");
    let doc = insert(&doc, &TOP_LEFT);
    let headers = pages(&doc, HeaderFooterRole::Default);
    assert_eq!(headers[0].0, ["{PAGE}"]);
    assert_eq!(headers[1].0, ["{PAGE}", "B"]);
}

#[test]
fn only_the_pages_of_that_kind_get_it() {
    use HeaderFooterRole::{Default, Even, First};
    let mut doc = sections(2)
        .with_updated_header_part("d", band(&["All"]))
        .set_section_hf_default_ref_at(at(0, 0), true, "d");
    doc.body_section.title_pg = true;
    let first = NewPageNumber {
        role: First,
        ..TOP_LEFT
    };
    let numbered = insert(&doc, &first);
    let of = |doc: &DocumentTree, role| -> Vec<Vec<String>> {
        pages(doc, role).into_iter().map(|(h, _)| h).collect()
    };
    assert_eq!(of(&numbered, Default), [["All"], ["All"]]);
    /* The first section has no first page of its own kind. */
    assert_eq!(of(&numbered, First), [vec![], vec!["{PAGE}".to_owned()]]);
    let numbered = insert(&numbered, &TOP_LEFT);
    assert_eq!(of(&numbered, Default), [["{PAGE}", "All"]; 2]);

    let even = NewPageNumber {
        role: Even,
        ..first
    };
    assert!(doc.try_insert_page_numbers(&even, None, None).is_none());
    doc.settings.even_and_odd_headers = true;
    assert_eq!(of(&insert(&doc, &even), Even), [["{PAGE}"]; 2]);
}

#[test]
fn removing_takes_the_number_and_the_words_that_go_with_it() {
    for (header, expected) in [
        ("Page {PAGE}", ""),
        ("Page {PAGE} of {NUMPAGES}", ""),
        ("page no. {PAGE}", ""),
        ("- {PAGE} -", ""),
        ("[{PAGE}]", ""),
        ("{PAGE} | P a g e", ""),
        ("صفحة {PAGE} من {NUMPAGES}", ""),
        ("第{PAGE}页共{NUMPAGES}页", ""),
        ("{PAGE}. oldal", ""),
        ("{ PAGE \\* ArabicDash }", ""),
        ("Report\tPage {PAGE}", "Report\t"),
        ("Report\t{PAGE}\t2026", "Report\t\t2026"),
        ("Page {PAGE} of {NUMPAGES}\t{DATE}", "\t{DATE}"),
        ("Annual report - {PAGE}", "Annual report"),
        ("Annual report, page {PAGE}", "Annual report"),
        ("Acme Inc. {PAGE}", "Acme Inc."),
        ("Report (draft) {PAGE}", "Report (draft)"),
        ("Report ({PAGE})", "Report"),
        ("{PAGE} | Annual report", "Annual report"),
        ("Page {PAGE}: Annual report", "Annual report"),
        ("Report {PAGE} of June", "Report of June"),
        ("{DATE} page {PAGE}", "{DATE}"),
        (
            "Of {NUMPAGES} pages, this is {PAGE}",
            "Of {NUMPAGES} pages, this is",
        ),
        ("{PAGE} and later {PAGE}", "and later"),
    ] {
        let lines = [header, "stays"];
        let expected = match expected {
            "" => vec!["stays"],
            text => vec![text, "stays"],
        };
        assert_eq!(removed(band(&lines)).unwrap(), expected, "{header}");
    }
    /* A page count alone is no page number. */
    assert_eq!(removed(band(&["{NUMPAGES} pages"])), None);
    assert_eq!(removed(band(&["Page 3"])), None);
}

#[test]
fn a_line_with_nothing_else_goes_and_a_needed_one_stays_empty() {
    assert_eq!(removed(band(&["{PAGE}"])).unwrap(), [""]);
    assert_eq!(removed(band(&["a", "\t{PAGE}"])).unwrap(), ["a"]);
    /* A table needs a line behind it, and one between two of them. */
    let t = || table(&[&["x"]]);
    let number = || Block::Paragraph(line("{PAGE}"));
    assert_eq!(removed(vec![t(), number()]).unwrap(), ["[x]", ""]);
    let two = vec![t(), number(), t(), Block::Paragraph(line("end"))];
    assert_eq!(removed(two).unwrap(), ["[x]", "", "[x]", "end"]);
    let front = vec![number(), t(), Block::Paragraph(line("end"))];
    assert_eq!(removed(front).unwrap(), ["[x]", "end"]);
}

/// Word keeps the number it puts in inside a content control of its own.
#[test]
fn the_wrapper_word_puts_around_a_number_goes_with_it() {
    let wrapped = |open: Option<u32>, close: Option<u32>, spelled: &str| {
        let mut p = line(spelled);
        let mut markup = BodyPassthrough::default();
        if let Some(id) = open {
            markup.before.push(BodyFragment::Open {
                id,
                open_xml: b"<w:sdt><w:sdtContent>".to_vec(),
                close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
            });
        }
        if let Some(id) = close {
            markup.after.push(BodyFragment::Close { id });
        }
        p.body_xml = Some(Box::new(markup));
        Block::Paragraph(p)
    };
    /* The markup in front of each block that is left, and behind it. */
    let ends = |blocks: Vec<Block>| -> Vec<(usize, usize)> {
        let doc = with_header(blocks)
            .try_remove_page_numbers(None, None)
            .unwrap();
        let at = |b: &Block| {
            b.body_xml()
                .map_or((0, 0), |m| (m.before.len(), m.after.len()))
        };
        doc.headers
            .values()
            .next()
            .unwrap()
            .iter()
            .map(at)
            .collect()
    };
    let own = vec![
        wrapped(Some(1), Some(1), "{PAGE}"),
        wrapped(None, None, "text"),
    ];
    assert_eq!(ends(own), [(0, 0)]);
    /* Around two paragraphs: the one that stays keeps both ends. */
    for (first, second) in [("{PAGE}", "text"), ("text", "{PAGE}")] {
        let both = vec![
            wrapped(Some(1), None, first),
            wrapped(None, Some(1), second),
        ];
        assert_eq!(ends(both), [(1, 1)], "{first} {second}");
    }
}

#[test]
fn a_table_goes_when_it_held_the_number_alone() {
    let end = || Block::Paragraph(line("end"));
    let scaffold = vec![table(&[&[""], &["Page {PAGE}"], &[""]]), end()];
    assert_eq!(removed(scaffold).unwrap(), ["end"]);
    let letterhead = vec![
        table(&[&["Acme"], &["Page {PAGE}"], &["2026", "{PAGE}"]]),
        end(),
    ];
    assert_eq!(removed(letterhead).unwrap(), ["[Acme||2026]", "end"]);
    /* One with a line of its own is not nothing. */
    let mut ruled = table(&[&["{PAGE}"]]);
    let stroke = BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: 4,
        ..Default::default()
    };
    let t = ruled.as_table_mut().unwrap();
    t.rows[0].cells[0].props.borders = Some(CellBorders {
        bottom: Some(stroke),
        ..Default::default()
    });
    assert_eq!(removed(vec![ruled, end()]).unwrap(), ["[]", "end"]);
}

fn text_box(at: u32, body: Vec<Block>) -> InlineObject {
    let story = TextBoxStory {
        body,
        ..Default::default()
    };
    InlineObject {
        at,
        kind: InlineKind::TextBox {
            story: Box::new(story),
            width_emu: 900_000,
            height_emu: 300_000,
        },
        anchor: Some(Box::new(FloatAnchor::default())),
        source_xml: None,
        drawing: None,
        look: None,
    }
}

#[test]
fn a_text_box_made_for_the_number_goes_with_it() {
    let with_box = |body: Vec<Block>| {
        let mut p = line("Acme\u{FFFC}");
        p.inline_objects.push(text_box(4, body));
        vec![Block::Paragraph(p)]
    };
    assert_eq!(removed(with_box(band(&["Page {PAGE}"]))).unwrap(), ["Acme"]);

    let doc = with_header(with_box(band(&["Annual report", "{PAGE}"])));
    let doc = doc.try_remove_page_numbers(None, None).expect("changed");
    let p = doc.headers["h"][0].as_paragraph().unwrap();
    assert_eq!(p.text, "Acme\u{FFFC}");
    let story = p.inline_objects[0].stories().next().unwrap();
    assert_eq!(shown(&story.body), ["Annual report"]);
    assert!(story.dirty, "the save writes it");
    assert!(doc.try_remove_page_numbers(None, None).is_none());
}

#[test]
fn removing_empties_the_header_and_the_footer_of_every_kind_of_page() {
    let doc = sections(2)
        .with_updated_header_part("d", band(&["Page {PAGE}", "All"]))
        .set_section_hf_default_ref_at(at(0, 0), true, "d")
        .with_updated_header_part("f", band(&["{PAGE}"]))
        .set_section_hf_ref_at(at(1, 0), true, HeaderFooterRole::First, Some("f"))
        .with_updated_footer_part("e", band(&["{PAGE}", "Foot"]))
        .set_section_hf_ref_at(at(1, 0), false, HeaderFooterRole::Even, Some("e"));
    assert!(doc.has_page_numbers_in(&doc.effective_sections()));
    let doc = doc.try_remove_page_numbers(None, None).expect("changed");
    assert_eq!(shown(&doc.headers["d"]), ["All"]);
    assert_eq!(shown(&doc.headers["f"]), [""]);
    assert_eq!(shown(&doc.footers["e"]), ["Foot"]);
}

/// A part no section names is not on a page.
#[test]
fn a_part_no_section_names_does_not_count() {
    let doc = DocumentTree::from_text("body").with_updated_header_part("x", band(&["{PAGE}"]));
    assert!(!doc.has_page_numbers_in(&doc.effective_sections()));
    assert!(doc.try_remove_page_numbers(None, None).is_none());
}

#[test]
fn a_place_in_the_edited_header_stays_beside_its_text() {
    let blocks = vec![
        Block::Paragraph(line("Page {PAGE}")),
        table(&[&["{PAGE}", "in"], &["x"]]),
        Block::Paragraph(line("Report {PAGE} end")),
        Block::Paragraph(line("{PAGE}")),
    ];
    let doc = with_header(blocks);
    let in_cell = |block, inner, offset| {
        let path = BlockPath::top(block)
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(inner));
        LogicalPos::new(path, offset)
    };
    let places = [
        /* In the line that goes: to what stands there now, the table. */
        (at(0, 3), in_cell(0, 0, 0)),
        /* A line further down in the cell. */
        (in_cell(1, 1, 2), in_cell(0, 0, 2)),
        /* In front of the number, in it and behind it. */
        (at(2, 3), at(1, 3)),
        (at(2, 8), at(1, 7)),
        (at(2, 12), at(1, 10)),
        /* The last line goes: to the end of what is in front of it. */
        (at(3, 1), at(1, 10)),
    ];
    let mut open = OpenBand {
        header: true,
        rid: "h".into(),
        carets: places.iter().map(|(from, _)| from.clone()).collect(),
    };
    let next = doc.try_remove_page_numbers(Some(&mut open), None).unwrap();
    assert_eq!(shown(&next.headers["h"]), ["[in|x]", "Report end"]);
    for ((from, to), now) in places.iter().zip(&open.carets) {
        assert_eq!(now, to, "{from:?}");
    }
    /* Another header's numbers move nothing here. */
    let mut other = OpenBand {
        header: false,
        rid: "h".into(),
        carets: vec![at(3, 1)],
    };
    doc.try_remove_page_numbers(Some(&mut other), None).unwrap();
    assert_eq!(other.carets, [at(3, 1)]);
}

#[test]
fn a_new_number_in_the_edited_header_takes_the_caret() {
    let doc = with_header(band(&["Report"]));
    let mut open = OpenBand {
        header: true,
        rid: "h".into(),
        carets: vec![at(0, 3), at(0, 6)],
    };
    let counted = NewPageNumber {
        with_count: true,
        ..TOP_LEFT
    };
    doc.try_insert_page_numbers(&counted, Some(&mut open), None)
        .unwrap();
    assert_eq!(open.carets, [at(0, 6), at(0, 6)], "behind 1 of 1");
    let mut below = OpenBand {
        carets: vec![at(0, 3)],
        ..open
    };
    let footer = number(false, NumberPlace::Left);
    doc.try_insert_page_numbers(&footer, Some(&mut below), None)
        .unwrap();
    assert_eq!(below.carets, [at(0, 3)], "the footer got it");
}

#[test]
fn a_section_counts_its_pages_as_told() {
    let doc = sections(2);
    let roman = PageNumType {
        start: Some(3),
        format: PageNumFormat::LowerRoman,
        chapter: None,
    };
    let next = doc.try_set_page_numbering_at(at(1, 0), roman).unwrap();
    let of = |d: &DocumentTree| -> Vec<PageNumType> {
        d.effective_sections().iter().map(|s| s.page_num).collect()
    };
    assert_eq!(of(&next), [PageNumType::default(), roman]);
    assert!(next.try_set_page_numbering_at(at(1, 0), roman).is_none());
    let back = next.try_set_page_numbering_at(at(1, 0), PageNumType::default());
    assert_eq!(of(&back.unwrap()), [PageNumType::default(); 2]);
}
