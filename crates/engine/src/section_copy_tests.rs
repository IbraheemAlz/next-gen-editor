//! Issue #1207 — section breaks in a copy, in the model: which breaks a slice
//! has, what a paste makes of them, and that a rejected one leaves nothing.

use super::*;
use crate::{PageGeometry, Paragraph, StyleRun};

fn text(p: &str) -> Block {
    Block::Paragraph(Paragraph::typed(p))
}

fn geometry(width: f32, height: f32) -> PageGeometry {
    PageGeometry {
        width,
        height,
        ..PageGeometry::a4()
    }
}

fn ending(p: &str, section: SectionProps) -> Block {
    let mut p = Paragraph::typed(p);
    p.section_end = Some(Box::new(section));
    Block::Paragraph(p)
}

fn header(rid: &str) -> HeaderFooterRefs {
    HeaderFooterRefs {
        default: Some(rid.into()),
        ..Default::default()
    }
}

/// "one" portrait with a header, "two" landscape in two columns, "three"
/// portrait behind a continuous break; all with the header of "one".
fn three_sections() -> DocumentTree {
    let mut doc = DocumentTree::from_blocks(vec![
        ending(
            "one",
            SectionProps {
                geometry: geometry(400.0, 500.0),
                header_refs: header("rIdH1"),
                ..Default::default()
            },
        ),
        ending(
            "two",
            SectionProps {
                geometry: geometry(500.0, 400.0),
                columns: ColumnSpec {
                    count: 2,
                    ..Default::default()
                },
                ..Default::default()
            },
        ),
        text("three"),
    ]);
    doc.body_section.geometry = geometry(400.0, 500.0);
    doc.body_section.section_type = SectionType::Continuous;
    doc.headers.insert("rIdH1".into(), vec![text("HEAD ONE")]);
    doc
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// Each section: its text, how wide its pages are, how many columns it has,
/// how it begins, and the text of the header its pages show.
fn told(doc: &DocumentTree) -> Vec<String> {
    let sections = doc.effective_sections();
    let shown = shown_by(&sections);
    let one = |(s, mut bands): (&Section, Bands)| {
        let texts = (s.start_block..s.end_block).filter_map(|i| {
            let p = doc.blocks.get(i as usize)?.as_paragraph()?;
            Some(p.text.clone())
        });
        let texts: Vec<String> = texts.collect();
        let head = bands.at((true, HeaderFooterRole::Default)).take();
        let head = head.and_then(|rid| {
            let blocks = doc.headers.get(rid.as_str())?;
            Some(blocks[0].as_paragraph()?.text.clone())
        });
        format!(
            "{} | {} | {} | {} | {}",
            texts.join("/"),
            s.geometry.width,
            s.columns.count,
            s.section_type.token(),
            head.unwrap_or_else(|| "-".into()),
        )
    };
    sections.iter().zip(shown).map(one).collect()
}

const STAMP: ReviewStamp<'_> = ReviewStamp {
    author: "A",
    date: "2026-12-25T01:00:00Z",
};

#[test]
fn a_break_goes_along_when_its_mark_does() {
    let doc = three_sections();
    let all = doc.slice_blocks(at(0, 0), doc.end_of_document());
    let kinds: Vec<_> = all
        .iter()
        .map(|b| b.as_paragraph()?.section_end.as_ref())
        .map(|section| section.map(|s| (s.geometry.width, s.section_type)))
        .collect();
    let next = SectionType::NextPage;
    /* The last text says which section it was in. */
    let continued = Some((400.0, SectionType::Continuous));
    assert_eq!(kinds, [Some((400.0, next)), Some((500.0, next)), continued]);
    /* A copy of one section, however whole, has none. */
    let one = doc.slice_blocks(at(1, 0), at(1, 3));
    assert!(!one.iter().any(ends_a_section));
    /* Up to the beginning of the next one. */
    let up_to = doc.slice_blocks(at(1, 0), at(2, 0));
    assert_eq!(up_to.len(), 2);
    assert!(ends_a_section(&up_to[0]));
    let two = up_to[0]
        .as_paragraph()
        .unwrap()
        .section_end
        .as_ref()
        .unwrap();
    /* It says which header it shows, which it had from the one in front. */
    assert_eq!(two.header_refs, header("rIdH1"));
}

#[test]
fn pasted_at_the_end_every_section_is_there_twice() {
    let doc = three_sections();
    let all = doc.slice_blocks(at(0, 0), doc.end_of_document());
    let (out, caret) = doc.paste_fragment(doc.end_of_document(), &all, None);
    assert_eq!(
        told(&out),
        [
            "one | 400 | 1 | nextPage | HEAD ONE",
            "two | 500 | 2 | nextPage | HEAD ONE",
            /* The text in front of the break is in the section it ends. */
            "threeone | 400 | 1 | continuous | HEAD ONE",
            "two | 500 | 2 | nextPage | HEAD ONE",
            "three | 400 | 1 | continuous | HEAD ONE",
        ]
    );
    assert_eq!(caret, at(4, 5));
    /* The header is one still: nobody asked for a second one. */
    assert_eq!(out.headers.len(), 1);
    let named = out.effective_sections();
    let named = named.iter().filter(|s| !s.header_refs.is_empty());
    assert_eq!(named.count(), 1);
}

#[test]
fn the_text_behind_the_last_break_stays_in_its_section() {
    let doc = three_sections();
    let (from_two, _) = (doc.slice_blocks(at(1, 0), at(2, 2)), ());
    /* Into the middle of "one". */
    let (out, caret) = doc.paste_fragment(at(0, 1), &from_two, None);
    assert_eq!(
        told(&out),
        [
            "otwo | 500 | 2 | nextPage | HEAD ONE",
            "thne | 400 | 1 | continuous | HEAD ONE",
            "two | 500 | 2 | nextPage | HEAD ONE",
            "three | 400 | 1 | continuous | HEAD ONE",
        ]
    );
    assert_eq!(caret, at(1, 2));
}

#[test]
fn a_header_that_comes_along_is_not_the_next_sections() {
    let doc = three_sections();
    let mut all = doc.slice_blocks(at(0, 0), at(1, 1));
    breaks_of(&mut all).next().unwrap().header_refs = header("ngeHf1");
    let band = PastedBand {
        header: true,
        rid: "ngeHf1".into(),
        body: vec![text("FOREIGN")],
    };
    /* The target shows none: the text behind has none still. */
    let mut bare = DocumentTree::from_blocks(vec![text("before after")]);
    bare.body_section.geometry = geometry(300.0, 300.0);
    let base = bare.with_pasted_bands(vec![band.clone()]);
    let (out, _) = base.paste_fragment(at(0, 7), &all, None);
    assert_eq!(
        told(&out),
        [
            "before one | 400 | 1 | nextPage | FOREIGN",
            "tafter | 300 | 1 | nextPage | ",
        ]
    );
    /* It shows one of the section in front: that one stays. */
    let base = doc.with_pasted_bands(vec![band]);
    let (out, _) = base.paste_fragment(at(2, 2), &all, None);
    assert_eq!(
        told(&out)[2..],
        [
            "thone | 400 | 1 | continuous | FOREIGN",
            "tree | 400 | 1 | nextPage | HEAD ONE",
        ]
    );
    assert_eq!(out.body_section.header_refs, header("rIdH1"));
}

#[test]
fn a_copy_without_a_header_takes_none_away() {
    let mut from = three_sections();
    from.headers.clear();
    let mut first = from.paragraph_at_path(&BlockPath::top(0)).unwrap().clone();
    first.section_end.as_mut().unwrap().header_refs = HeaderFooterRefs::default();
    from.blocks.set(0, Block::Paragraph(first));
    let all = from.slice_blocks(at(0, 0), from.end_of_document());
    let mut doc = DocumentTree::from_blocks(vec![text("before after")]);
    doc.headers.insert("rId9".into(), vec![text("MINE")]);
    doc.body_section.header_refs = header("rId9");
    let (out, _) = doc.paste_fragment(at(0, 7), &all, None);
    assert!(
        told(&out).iter().all(|s| s.ends_with("| MINE")),
        "{:?}",
        told(&out)
    );
}

#[test]
fn a_rejected_paste_leaves_nothing() {
    let doc = three_sections();
    let mut all = doc.slice_blocks(at(0, 0), doc.end_of_document());
    let foreign = PastedBand {
        header: true,
        rid: "ngeHf1".into(),
        body: vec![text("FOREIGN")],
    };
    for own_header in [false, true] {
        if own_header {
            breaks_of(&mut all).next().unwrap().header_refs = header("ngeHf1");
        }
        for (block, offset) in [(0, 0), (0, 1), (1, 3), (2, 0), (2, 5)] {
            let base = doc.with_pasted_bands(vec![foreign.clone()]);
            let (out, _) = base.paste_fragment(at(block, offset), &all, Some(STAMP));
            assert_eq!(out.effective_sections().len(), 5);
            let back = out.resolve_all_revisions(false);
            assert_eq!(told(&back), told(&doc), "at {block}, {offset}");
            assert_eq!(
                back.effective_sections(),
                doc.effective_sections(),
                "at {block}, {offset}"
            );
            let kept = out.resolve_all_revisions(true);
            assert_eq!(told(&kept), told(&out));
        }
    }
    /* Also where the document shows no header at all. */
    let mut bare = DocumentTree::from_blocks(vec![text("before after")]);
    bare.body_section.section_type = SectionType::OddPage;
    let base = bare.with_pasted_bands(vec![foreign]);
    let (out, _) = base.paste_fragment(at(0, 7), &all, Some(STAMP));
    let back = out.resolve_all_revisions(false);
    assert_eq!(back.effective_sections(), bare.effective_sections());
}

#[test]
fn what_was_cut_out_goes_back_as_it_was() {
    let doc = three_sections();
    for (from, to) in [
        (at(1, 0), at(2, 0)),
        (at(0, 1), at(2, 2)),
        (at(1, 1), at(2, 5)),
    ] {
        let whole = from.offset == 0;
        let copy = doc.slice_blocks(from.clone(), to.clone());
        let cut = doc.delete_range(from.clone(), to);
        assert!(cut.effective_sections().len() < 3);
        let (mut back, _) = cut.paste_fragment(from.clone(), &copy, None);
        /* Text that stayed begins as it did behind the cut. */
        if !whole {
            let PathStep::Block(at) = from.path.steps[0] else {
                unreachable!();
            };
            back.change_section_at(at, |s| s.begin_with(SectionType::NextPage));
        }
        assert_eq!(told(&back), told(&doc));
        assert_eq!(back.effective_sections(), doc.effective_sections());
    }
}

#[test]
fn a_cell_takes_no_break() {
    let doc = three_sections();
    let all = doc.slice_blocks(at(0, 0), doc.end_of_document());
    let with_table = DocumentTree::from_text("x").insert_table(BlockPath::top(0), 1, 1);
    let cell = BlockPath {
        steps: vec![
            PathStep::Block(0),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(0),
        ],
    };
    let (out, _) = with_table.paste_fragment(LogicalPos::new(cell.clone(), 0), &all, None);
    assert_eq!(out.effective_sections().len(), 1);
    let held = out.block_at(&BlockPath::top(0)).and_then(Block::as_table);
    let held = &held.unwrap().rows.get(0).unwrap().cells[0].blocks;
    assert_eq!(held.len(), 3);
    assert!(!held.iter().any(ends_a_section));
}

#[test]
fn a_hidden_paragraph_hands_its_break_on() {
    let mut doc = three_sections();
    let mut one = doc.paragraph_at_path(&BlockPath::top(0)).unwrap().clone();
    let hidden = crate::SpanStyle {
        vanish: Some(true),
        ..Default::default()
    };
    one.spans = vec![StyleRun {
        start: 0,
        end: 3,
        style: hidden.clone(),
    }];
    one.mark_style = Some(Box::new(hidden));
    doc.blocks.set(0, Block::Paragraph(one));
    let all = doc.slice_blocks(at(0, 0), doc.end_of_document());
    let texts: Vec<_> = all
        .iter()
        .map(|b| b.as_paragraph().unwrap().text.as_str())
        .collect();
    assert_eq!(texts, ["", "two", "three"]);
    assert!(ends_a_section(&all[0]));
}
