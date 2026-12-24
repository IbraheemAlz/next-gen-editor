//! Issue #863 — page numbers in the header or footer of a section.

use super::*;
use crate::{BodyFragment, BodyPassthrough};
use crate::{Section, SectionType, SpanStyle};

const CENTER: PageNumbers = PageNumbers {
    top: false,
    side: PageSide::Center,
    total: false,
    rtl: false,
};

fn doc() -> DocumentTree {
    DocumentTree::from_paragraphs(["one".into(), "two".into(), "three".into()])
}

/// The paragraphs of a band: text, alignment, the instructions of its fields.
fn band(blocks: &[Block]) -> Vec<(String, Option<Alignment>, Vec<String>)> {
    blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .map(|p| {
            let codes = p.fields.iter().map(|f| f.instruction.clone()).collect();
            (p.text.clone(), p.props.alignment, codes)
        })
        .collect()
}

fn footer(d: &DocumentTree, section: usize) -> Vec<(String, Option<Alignment>, Vec<String>)> {
    let refs = resolve_hf_inheritance(&d.effective_sections());
    refs[section]
        .1
        .resolve(HeaderFooterRole::Default)
        .map(|rid| band(&d.footers[rid]))
        .unwrap_or_default()
}

fn number(
    text: &str,
    align: Alignment,
    codes: &[&str],
) -> (String, Option<Alignment>, Vec<String>) {
    let codes = codes.iter().map(|c| (*c).to_owned()).collect();
    (text.to_owned(), Some(align), codes)
}

/// `d` with `paragraphs` in the footer of its first section.
fn with_footer(d: &DocumentTree, paragraphs: Vec<Paragraph>) -> DocumentTree {
    let blocks = paragraphs.into_iter().map(Block::Paragraph).collect();
    d.with_updated_footer_part("rId7", blocks)
        .set_section_hf_ref_at(
            LogicalPos::new(BlockPath::top(0), 0),
            false,
            HeaderFooterRole::Default,
            Some("rId7"),
        )
}

#[test]
fn a_number_is_a_paragraph_of_its_own_on_a_side_of_the_page() {
    let d = doc()
        .try_set_page_numbers(1, Some(CENTER))
        .expect("a change");
    assert_eq!(footer(&d, 0), [number("1", Alignment::Center, &["PAGE"])]);
    assert!(d.headers.is_empty());

    /* The same again is no change; another side and form replace it. */
    assert!(d.try_set_page_numbers(0, Some(CENTER)).is_none());
    let right = PageNumbers {
        side: PageSide::Right,
        total: true,
        ..CENTER
    };
    let d = d.try_set_page_numbers(0, Some(right)).expect("a change");
    assert_eq!(
        footer(&d, 0),
        [number("Page 1 of 1", Alignment::End, &["PAGE", "NUMPAGES"])]
    );
    /* At the top it is another band: the one at the bottom stays. */
    let top = PageNumbers {
        top: true,
        ..CENTER
    };
    let d = d.try_set_page_numbers(0, Some(top)).expect("a change");
    assert_eq!(footer(&d, 0).len(), 1);
    assert_eq!(d.headers.len(), 1);

    let d = d.try_set_page_numbers(0, None).expect("a change");
    assert_eq!(footer(&d, 0)[0].0, "");
    assert!(d.headers.values().all(|b| band(b)[0].0.is_empty()));
    assert!(d.try_set_page_numbers(0, None).is_none());
}

#[test]
fn left_and_right_are_sides_of_the_page_in_a_right_to_left_text_too() {
    let left = PageNumbers {
        side: PageSide::Left,
        total: true,
        rtl: true,
        ..CENTER
    };
    let d = doc().try_set_page_numbers(0, Some(left)).expect("a change");
    assert_eq!(
        footer(&d, 0),
        [number("صفحة 1 من 1", Alignment::End, &["PAGE", "NUMPAGES"])]
    );
    let p = d.footers.values().next().unwrap()[0]
        .as_paragraph()
        .unwrap();
    assert_eq!(p.direct_overrides.direction, Some(TextDirection::Rtl));

    /* Hebrew: no words of ours, still both numbers. */
    let mut hebrew = doc();
    hebrew.style_run_defaults.lang = Some(Box::new(crate::Lang {
        bidi: Some("he-IL".into()),
        ..Default::default()
    }));
    let d = hebrew
        .try_set_page_numbers(0, Some(left))
        .expect("a change");
    assert_eq!(footer(&d, 0)[0].0, "1 / 1");
    let d = d.try_set_page_numbers(0, None).expect("a change");
    assert_eq!(footer(&d, 0)[0].0, "");

    /* Back to left-to-right: the paragraph turns round with it. */
    let d = doc().try_set_page_numbers(0, Some(left)).unwrap();
    let d = d.try_set_page_numbers(0, Some(CENTER)).expect("a change");
    assert_eq!(footer(&d, 0), [number("1", Alignment::Center, &["PAGE"])]);
}

#[test]
fn the_text_of_a_footer_stays_under_its_number() {
    let text = Paragraph {
        text: "Confidential".into(),
        ..Default::default()
    };
    let d = with_footer(&doc(), vec![text]);
    let d = d.try_set_page_numbers(0, Some(CENTER)).expect("a change");
    assert_eq!(
        footer(&d, 0),
        [
            number("1", Alignment::Center, &["PAGE"]),
            ("Confidential".into(), None, vec![])
        ]
    );
    let d = d.try_set_page_numbers(0, None).expect("a change");
    assert_eq!(footer(&d, 0), [("Confidential".into(), None, vec![])]);
}

#[test]
fn a_number_inside_a_line_goes_and_the_line_stays() {
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let line = DocumentTree::from_text("Report")
        .insert_text(at(6), " - Page ")
        .insert_field_at(at(14), "PAGE \\* MERGEFORMAT", "3")
        .insert_text(at(15), " of ")
        .insert_field_at(at(19), "NUMPAGES", "9")
        .insert_text(at(20), " - draft");
    let line = line.blocks[0].as_paragraph().unwrap().clone();
    assert_eq!(line.text, "Report - Page 3 of 9 - draft");
    let dashes = DocumentTree::from_text("-  -").insert_field_at(at(2), "PAGE", "3");
    let dashes = dashes.blocks[0].as_paragraph().unwrap().clone();
    let french = DocumentTree::from_text(" sur ")
        .insert_field_at(at(5), "NUMPAGES", "9")
        .insert_field_at(at(0), "PAGE", "3");
    let french = french.blocks[0].as_paragraph().unwrap().clone();
    assert_eq!(french.text, "3 sur 9");
    let d = with_footer(&doc(), vec![dashes, french, line]);
    let d = d.try_set_page_numbers(0, None).expect("a change");
    assert_eq!(footer(&d, 0), [("Report -  - draft".into(), None, vec![])]);
}

/// Word keeps the number it puts in inside a content control of its own.
#[test]
fn the_wrapper_word_puts_around_a_number_goes_with_it() {
    let wrapped = |open: Option<u32>, close: Option<u32>, text: &str| {
        let at = LogicalPos::new(BlockPath::top(0), 0);
        let doc = if text.is_empty() {
            DocumentTree::from_text("").insert_field_at(at, "PAGE", "1")
        } else {
            DocumentTree::from_text(text)
        };
        let mut p = doc.blocks[0].as_paragraph().unwrap().clone();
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
        p
    };
    let ends = |d: &DocumentTree| -> Vec<(usize, usize)> {
        let at = |b: &Block| {
            b.body_xml()
                .map_or((0, 0), |m| (m.before.len(), m.after.len()))
        };
        d.footers["rId7"].iter().map(at).collect()
    };
    let own = with_footer(
        &doc(),
        vec![wrapped(Some(1), Some(1), ""), wrapped(None, None, "text")],
    );
    let own = own.try_set_page_numbers(0, None).expect("a change");
    assert_eq!(ends(&own), [(0, 0)]);

    /* Around two paragraphs: the other one keeps both ends. */
    for (a, b) in [("", "text"), ("text", "")] {
        let both = with_footer(
            &doc(),
            vec![wrapped(Some(1), None, a), wrapped(None, Some(1), b)],
        );
        let both = both.try_set_page_numbers(0, None).expect("a change");
        assert_eq!(footer(&both, 0), [("text".into(), None, vec![])]);
        assert_eq!(ends(&both), [(1, 1)], "{a:?} {b:?}");
    }
}

fn three_sections() -> DocumentTree {
    let mut d = doc();
    for i in [0, 1] {
        let Some(Block::Paragraph(p)) = d.blocks.get_mut(i) else {
            panic!("a paragraph")
        };
        p.section_end = Some(Box::new(crate::SectionProps {
            section_type: SectionType::NextPage,
            ..Default::default()
        }));
    }
    d
}

#[test]
fn linked_sections_share_their_number_and_an_own_footer_keeps_to_itself() {
    let d = three_sections();
    assert_eq!(d.effective_sections().len(), 3);
    /* No section has a footer: all are linked, the number shows in all. */
    let d = d.try_set_page_numbers(2, Some(CENTER)).expect("a change");
    for i in 0..3 {
        assert_eq!(footer(&d, i)[0].0, "1", "section {i}");
    }
    assert_eq!(d.footers.len(), 1);

    /* The second has one of its own: the third is linked to that one. */
    let own = vec![Block::Paragraph(Paragraph::default())];
    let d = d
        .with_updated_footer_part("rId9", own)
        .set_section_hf_ref_at(
            LogicalPos::new(BlockPath::top(1), 0),
            false,
            HeaderFooterRole::Default,
            Some("rId9"),
        );
    let total = PageNumbers {
        total: true,
        ..CENTER
    };
    let d = d.try_set_page_numbers(2, Some(total)).expect("a change");
    assert_eq!(footer(&d, 0)[0].0, "1");
    assert_eq!(footer(&d, 1)[0].0, "Page 1 of 1");
    assert_eq!(footer(&d, 2)[0].0, "Page 1 of 1");
    let d = d.try_set_page_numbers(0, None).expect("a change");
    assert_eq!(footer(&d, 0)[0].0, "");
    assert_eq!(footer(&d, 1)[0].0, "Page 1 of 1");
}

#[test]
fn even_pages_get_one_too_and_a_title_page_does_not() {
    let mut d = doc();
    d.settings.even_and_odd_headers = true;
    d.body_section.title_pg = true;
    let d = d.try_set_page_numbers(0, Some(CENTER)).expect("a change");
    let section: Section = d.effective_sections().remove(0);
    let refs = section.footer_refs;
    assert!(refs.first.is_none());
    for role in [HeaderFooterRole::Default, HeaderFooterRole::Even] {
        assert_eq!(band(&d.footers[refs.resolve(role).unwrap()])[0].0, "1");
    }
    let d = d.try_set_page_numbers(0, None).expect("a change");
    assert!(d.footers.values().all(|b| band(b)[0].0.is_empty()));
}

/// A footer that is a table: the number in a cell goes, the table stays.
#[test]
fn a_number_in_a_cell_goes_and_the_cell_stays() {
    let table = DocumentTree::from_text("after").insert_table(BlockPath::top(0), 1, 2);
    let cell = |col| {
        let steps = vec![
            crate::PathStep::Block(0),
            crate::PathStep::Cell { row: 0, col },
            crate::PathStep::Block(0),
        ];
        LogicalPos::new(BlockPath { steps }, 0)
    };
    let table = table
        .insert_text(cell(0), "Title")
        .insert_field_at(cell(1), "PAGE", "1");
    let d = doc()
        .with_updated_footer_part("rId7", table.blocks.iter().cloned().collect())
        .set_section_hf_ref_at(
            LogicalPos::new(BlockPath::top(0), 0),
            false,
            HeaderFooterRole::Default,
            Some("rId7"),
        );
    let d = d.try_set_page_numbers(0, None).expect("a change");
    let Block::Table(t) = &d.footers["rId7"][0] else {
        panic!("the table stays")
    };
    let texts: Vec<String> = t.rows[0]
        .cells
        .iter()
        .map(|c| band(&c.blocks).into_iter().map(|p| p.0).collect())
        .collect();
    assert_eq!(texts, ["Title", ""]);
    assert!(t.dirty);
}

/// The look of the number somebody gave it: a new place keeps the style.
#[test]
fn a_new_number_takes_the_style_of_the_band() {
    let mut text = Paragraph {
        text: "Confidential".into(),
        style_id: Some("Footer".into()),
        ..Default::default()
    };
    text.spans.push(crate::StyleRun {
        start: 0,
        end: 12,
        style: SpanStyle {
            bold: Some(true),
            ..Default::default()
        },
    });
    let d = with_footer(&doc(), vec![text])
        .try_set_page_numbers(0, Some(CENTER))
        .expect("a change");
    let p = d.footers["rId7"][0].as_paragraph().unwrap();
    assert_eq!(p.style_id.as_deref(), Some("Footer"));
    assert!(p.spans.is_empty());
}
