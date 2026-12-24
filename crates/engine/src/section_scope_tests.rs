//! Issue #998 — a page-setup command reaches every section the selection
//! touches, as one change.

use crate::page_decor::{LineNumberingPatch, PageBorderScope, PageBordersPatch};
use crate::*;

fn para(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Paragraph::default()
    }
}

fn section(geometry: PageGeometry) -> SectionProps {
    SectionProps {
        geometry,
        ..SectionProps::default()
    }
}

/// Four sections of two paragraphs each: Letter, A4, Letter, A4. Blocks
/// 0-1, 2-3, 4-5 and 6-7.
fn four() -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = (0..8)
        .map(|i| {
            let mut p = para(&format!("paragraph {i}"));
            let page = [PageGeometry::letter(), PageGeometry::a4()][i / 2 % 2];
            if i % 2 == 1 && i < 7 {
                p.section_end = Some(Box::new(section(page)));
            }
            Block::Paragraph(p)
        })
        .collect();
    doc.body_section = section(PageGeometry::a4());
    doc
}

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn range(from: (u32, u32), to: (u32, u32)) -> SectionScope {
    SectionScope::Range {
        from: pos(from.0, from.1),
        to: pos(to.0, to.1),
        with_end_mark: false,
    }
}

/// The sections `scope` holds, as 0-based numbers.
fn touched(doc: &DocumentTree, scope: &SectionScope) -> Vec<usize> {
    let mut out = Vec::new();
    let _ = doc.try_update_sections(scope, |section, _| {
        if section.selected {
            out.push(section.index);
        }
    });
    out
}

#[test]
fn a_selection_is_for_every_section_it_touches() {
    let doc = four();
    for block in 0..8 {
        let caret = pos(block, 0);
        let own = vec![block as usize / 2];
        assert_eq!(touched(&doc, &SectionScope::At(caret)), own, "{block}");
        assert_eq!(
            touched(&doc, &range((block, 0), (block, 0))),
            own,
            "{block}"
        );
    }
    assert_eq!(touched(&doc, &range((0, 3), (1, 2))), [0]);
    assert_eq!(touched(&doc, &range((1, 11), (2, 1))), [0, 1]);
    assert_eq!(touched(&doc, &range((3, 0), (7, 2))), [1, 2, 3]);
    assert_eq!(touched(&doc, &SectionScope::Document), [0, 1, 2, 3]);
    /* A path nothing is at: the last section, as for a caret. */
    assert_eq!(touched(&doc, &SectionScope::At(pos(99, 0))), [3]);
}

/// A selection dragged to the start of the next section holds the break in
/// front of it and nothing of the section.
#[test]
fn a_section_that_only_starts_where_the_selection_ends_is_not_touched() {
    let doc = four();
    assert_eq!(touched(&doc, &range((0, 0), (2, 0))), [0]);
    assert_eq!(
        touched(&doc, &range((0, 0), (3, 0))),
        [0, 1],
        "a paragraph of it"
    );
    /* With the mark behind it (Select All on an empty last section) it is. */
    let all = SectionScope::Range {
        from: pos(0, 0),
        to: pos(6, 0),
        with_end_mark: true,
    };
    assert_eq!(touched(&doc, &all), [0, 1, 2, 3]);
    /* Hidden text in front of the end is nothing a reader selected. */
    let mut hidden = doc.clone();
    let p = hidden.blocks[2].as_paragraph_mut().expect("p");
    p.spans.push(StyleRun {
        start: 0,
        end: 4,
        style: SpanStyle {
            vanish: Some(true),
            ..SpanStyle::default()
        },
    });
    assert_eq!(touched(&hidden, &range((0, 0), (2, 4))), [0]);
    assert_eq!(touched(&hidden, &range((0, 0), (2, 5))), [0, 1]);
}

/// Narrow margins for three of four sections: one new document, the fourth
/// and every section that had them already keep their bytes.
#[test]
fn margins_reach_the_selected_sections_and_no_other() {
    let doc = four().set_section_margins_at(pos(2, 0), 36.0, 36.0, 36.0, 36.0);
    let narrow = PageSetupChange {
        margins: PageMargins::all(36.0, 36.0, 36.0, 36.0),
        ..PageSetupChange::default()
    };
    let mut clean = doc.clone();
    for i in 0..8 {
        clean.blocks[i].as_paragraph_mut().expect("p").dirty = false;
    }
    let next = clean
        .try_set_page_setup_at(range((0, 2), (5, 1)), &narrow)
        .expect("they fit")
        .expect("a change");
    let left: Vec<f32> = next
        .section_props()
        .map(|s| s.geometry.margin_left)
        .collect();
    assert_eq!(left, [36.0, 36.0, 36.0, 72.0]);
    let dirty: Vec<usize> = (0..8)
        .filter(|&i| next.blocks[i].as_paragraph().expect("p").dirty)
        .collect();
    assert_eq!(dirty, [1, 5], "the second section had them already");
    let again = next.try_set_page_setup_at(range((0, 2), (5, 1)), &narrow);
    assert_eq!(again.map(|d| d.is_none()), Ok(true));
}

/// Each section keeps its own paper and turns its own margins; explicit
/// columns fill each one's own text width.
#[test]
fn every_section_is_changed_on_its_own_page() {
    let doc = four()
        .set_section_margins_at(pos(2, 0), 10.0, 20.0, 30.0, 40.0)
        .set_section_orientation_at(pos(4, 0), true);
    let turned = doc
        .try_set_page_setup_at(
            SectionScope::Document,
            &PageSetupChange {
                landscape: Some(true),
                ..PageSetupChange::default()
            },
        )
        .expect("they fit")
        .expect("a change");
    let pages: Vec<(f32, f32)> = turned
        .section_props()
        .map(|s| (s.geometry.width, s.geometry.margin_top))
        .collect();
    let long = PageGeometry::a4().height;
    assert_eq!(
        pages,
        [(792.0, 72.0), (long, 40.0), (792.0, 72.0), (long, 72.0)],
        "the third one lay that way already"
    );
    let cols = vec![
        ColumnDef {
            width_pt: 100.0,
            space_pt: 20.0,
        },
        ColumnDef {
            width_pt: 200.0,
            space_pt: 0.0,
        },
    ];
    let columns = turned
        .try_set_section_columns_at(
            SectionScope::Document,
            ColumnSpec::uneven(cols.clone(), 20.0),
            None,
        )
        .expect("columns");
    for s in columns.section_props() {
        let sum: f32 = s.columns.cols.iter().map(|c| c.width_pt + c.space_pt).sum();
        assert!(
            (sum - columns.text_width_of(s.geometry)).abs() < 0.06,
            "{s:?}"
        );
    }
    assert!(
        columns
            .try_set_section_columns_at(
                SectionScope::Document,
                ColumnSpec::uneven(cols, 20.0),
                None
            )
            .is_none()
    );
}

/// One section without room refuses the whole change.
#[test]
fn a_page_without_room_refuses_all_of_them() {
    let small = PageGeometry {
        width: 200.0,
        height: 300.0,
        margin_left: 20.0,
        margin_right: 20.0,
        ..PageGeometry::letter()
    };
    let mut doc = four();
    doc.blocks[3].as_paragraph_mut().expect("p").section_end = Some(Box::new(section(small)));
    let wide = PageSetupChange {
        margins: PageMargins::all(72.0, 100.0, 72.0, 100.0),
        ..PageSetupChange::default()
    };
    let refused = doc
        .try_set_page_setup_at(SectionScope::Document, &wide)
        .expect_err("no text on the small page");
    assert_eq!(refused.page.width, 200.0);
    assert!(
        doc.try_set_page_setup_at(range((4, 0), (7, 1)), &wide)
            .is_ok(),
        "the others have room"
    );
}

/// Line numbers and a border of "this section" go to every selected one; the
/// border keeps each section's own line.
#[test]
fn line_numbers_and_section_borders_reach_them_too() {
    let numbers = Some(LineNumberingPatch {
        count_by: Some(5),
        ..LineNumberingPatch::default()
    });
    let doc = four();
    let numbered = doc
        .try_set_line_numbering_at(range((3, 0), (4, 1)), numbers)
        .expect("numbers");
    let on: Vec<bool> = numbered
        .section_props()
        .map(|s| s.line_numbering.is_some())
        .collect();
    assert_eq!(on, [false, true, true, false]);

    let set = |doc: &DocumentTree, scope: SectionScope, patch: PageBordersPatch| {
        doc.try_set_page_borders_at(scope, &patch, PageBorderScope::Section)
            .expect("a border")
    };
    let dashed = PageBordersPatch {
        style: Some(BorderStyle::Dashed),
        ..PageBordersPatch::default()
    };
    let one = set(&doc, pos(2, 0).into(), dashed);
    let red = PageBordersPatch {
        color: Some(Some([255, 0, 0, 255])),
        ..PageBordersPatch::default()
    };
    let three = set(&one, range((0, 0), (5, 1)), red);
    let tops: Vec<Option<(BorderStyle, Option<[u8; 4]>)>> = three
        .section_props()
        .map(|s| {
            let top = s.page_borders.as_ref()?.top.as_ref()?;
            Some((top.style.clone(), top.color))
        })
        .collect();
    let red = Some([255, 0, 0, 255]);
    assert_eq!(
        tops,
        [
            Some((BorderStyle::Single, red)),
            Some((BorderStyle::Dashed, red)),
            Some((BorderStyle::Single, red)),
            None
        ]
    );
}
