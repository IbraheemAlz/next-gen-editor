//! Issue #1381 — a list of contents put in at the end of a section stands in
//! that section: the break at the end of its last paragraph stays behind it.

use crate::*;

const ME: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer",
    date: "2026-12-24T09:00:00Z",
};

/// "one", then `last`, which ends a section of two columns on a small page,
/// then "next" on the last section's page.
fn two_sections(last: &str, style: &str, starts: SectionType) -> DocumentTree {
    let texts = ["one", last, "next"].map(str::to_owned);
    let (mut doc, style) = DocumentTree::from_paragraphs(texts).with_style_for(style);
    let ends = SectionProps {
        geometry: PageGeometry {
            width: 400.0,
            ..PageGeometry::a4()
        },
        columns: ColumnSpec::equal(2, 18.0),
        title_pg: true,
        ..SectionProps::default()
    };
    mutate_paragraph_in_top(&mut doc.blocks, &BlockPath::top(1), |p| {
        p.style_id = Some(style);
        p.section_end = Some(Box::new(ends));
    })
    .expect("a paragraph");
    doc.body_section.section_type = starts;
    doc
}

fn put_in(doc: &DocumentTree, block: u32, offset: usize) -> (DocumentTree, u32) {
    let at = LogicalPos::new(BlockPath::top(block), offset as u32);
    let put = doc.insert_toc_at(&at, &TocSwitches::default());
    let (doc, list) = put.expect("a place");
    (doc, list.top_block_index())
}

/// Every block as one sees it, and the section that ends in it.
fn page(doc: &DocumentTree) -> Vec<String> {
    let block = |b: &Block| match b {
        Block::Table(_) => "a table".to_owned(),
        Block::Paragraph(p) => format!("{:?} {:?} {:?}", p.text, p.style_id, p.section_end),
    };
    doc.blocks.iter().map(block).collect()
}

/// The block in which the first section ends.
fn end_of_first(doc: &DocumentTree) -> usize {
    let ends = |b: &Block| matches!(b, Block::Paragraph(p) if p.section_end.is_some());
    doc.blocks.iter().position(ends).expect("a section break")
}

#[test]
fn a_list_at_the_end_of_a_section_is_of_that_section() {
    for starts in [SectionType::NextPage, SectionType::Continuous] {
        for (last, style) in [("wide", "Normal"), ("Chapter", "Heading1"), ("", "Normal")] {
            let before = two_sections(last, style, starts);
            let (out, list) = put_in(&before, 1, last.len());
            let list = list as usize;
            assert!(list < end_of_first(&out), "{last:?}: in front of the break");
            assert!(out.toc_regions().iter().any(|r| r.first as usize == list));
            /* The two sections and what is in the second one are as before. */
            let said = |d: &DocumentTree| d.section_props().cloned().collect::<Vec<_>>();
            assert_eq!(said(&out), said(&before), "{last:?}");
            assert_eq!(page(&out).last(), page(&before).last());
            assert_eq!(end_of_first(&out) + 2, out.blocks.len(), "{last:?}");
            /* What stood there stands in front of the list, as it was. */
            let Block::Paragraph(p) = &out.blocks[1] else {
                panic!("a paragraph")
            };
            if !last.is_empty() {
                assert_eq!((p.text.as_str(), list), (last, 2));
            }
        }
    }
}

#[test]
fn a_list_at_the_end_of_the_document_stands_behind_its_last_paragraph() {
    let doc = two_sections("wide", "Normal", SectionType::NextPage);
    let (out, list) = put_in(&doc, 2, 4);
    assert_eq!((list, out.blocks.len()), (3, 4));
    assert_eq!(page(&out)[..3], page(&doc)[..]);
}

#[test]
fn a_rejected_list_gives_the_end_of_the_section_back() {
    for (last, style) in [("wide", "Normal"), ("Chapter", "Heading1"), ("", "Normal")] {
        let before = two_sections(last, style, SectionType::NextPage);
        let (stub, list) = put_in(&before, 1, last.len());
        let (built, _) = stub.regenerate_tocs(&|_| Some("1".to_owned()));
        let split = stub.blocks.len() > before.blocks.len() + 1;
        let out = built.toc_recorded(&BlockPath::top(list), split, ME);
        let back = out.resolve_all_revisions(false);
        assert_eq!(page(&back), page(&before), "{last:?}");
        let kept = out.resolve_all_revisions(true);
        assert_eq!(page(&kept), page(&built), "{last:?}");
    }
}
