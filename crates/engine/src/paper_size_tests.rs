//! Issue #863 — Layout > Size: the paper of a section as one part of its
//! page setup.

use crate::*;

const A4: PaperSize = PaperSize {
    width: 595.3,
    height: 841.9,
};
const LEGAL: PaperSize = PaperSize {
    width: 612.0,
    height: 1008.0,
};

/// Two sections: Letter portrait, then Letter on its side.
fn two_sections() -> DocumentTree {
    let mut doc = DocumentTree::from_text("one");
    let second = doc.blocks[0].clone();
    doc.blocks.push_back(second);
    let portrait = SectionProps {
        geometry: PageGeometry::letter(),
        ..SectionProps::default()
    };
    doc.blocks[0]
        .as_paragraph_mut()
        .expect("paragraph")
        .section_end = Some(Box::new(portrait));
    doc.body_section.geometry = PageGeometry {
        width: 792.0,
        height: 612.0,
        ..PageGeometry::letter()
    };
    doc
}

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn on(paper: PaperSize) -> PageSetupChange {
    PageSetupChange {
        paper: Some(paper),
        ..PageSetupChange::default()
    }
}

fn sides(doc: &DocumentTree, block: u32) -> (f32, f32) {
    let g = doc.section_geometry_at(&at(block));
    (g.width, g.height)
}

/// A sheet lies the way the page lies, whichever of its sides is named
/// first, and only the caret's section is printed on it.
#[test]
fn a_paper_keeps_the_way_the_page_lies_and_the_other_sections() {
    let doc = two_sections();
    let turned = PaperSize {
        width: A4.height,
        height: A4.width,
    };
    for paper in [A4, turned] {
        let first = doc.try_set_page_setup_at(at(0), &on(paper));
        let first = first.expect("it fits").expect("a change");
        assert_eq!(sides(&first, 0), (595.3, 841.9));
        assert_eq!(sides(&first, 1), (792.0, 612.0));
        let second = doc.try_set_page_setup_at(at(1), &on(paper));
        let second = second.expect("it fits").expect("a change");
        assert_eq!(sides(&second, 0), (612.0, 792.0));
        assert_eq!(sides(&second, 1), (841.9, 595.3));
    }
}

/// With an orientation beside it the sheet lies as that says.
#[test]
fn a_paper_and_an_orientation_are_one_change() {
    let doc = two_sections();
    for (landscape, want) in [(true, (1008.0, 612.0)), (false, (612.0, 1008.0))] {
        let change = PageSetupChange {
            landscape: Some(landscape),
            ..on(LEGAL)
        };
        for block in [0, 1] {
            let next = doc.try_set_page_setup_at(at(block), &change);
            let next = next.expect("it fits").expect("a change");
            assert_eq!(sides(&next, block), want);
        }
    }
}

/// The margins stay where they are, and so do the header and the footer; the
/// widths of uneven columns follow the text area.
#[test]
fn a_paper_moves_no_margin_and_keeps_the_columns_in_proportion() {
    let doc = two_sections();
    let cols = ColumnSpec::uneven(
        vec![
            ColumnDef {
                width_pt: 132.0,
                space_pt: 36.0,
            },
            ColumnDef {
                width_pt: 300.0,
                space_pt: 0.0,
            },
        ],
        36.0,
    );
    let doc = doc
        .try_set_section_columns_at(at(0), cols, None)
        .expect("an edit");
    let next = doc.try_set_page_setup_at(at(0), &on(A4));
    let next = next.expect("it fits").expect("a change");
    let (was, now) = (
        doc.section_geometry_at(&at(0)),
        next.section_geometry_at(&at(0)),
    );
    let margins = |g: &PageGeometry| {
        [
            g.margin_top,
            g.margin_right,
            g.margin_bottom,
            g.margin_left,
            g.header_offset,
            g.footer_offset,
        ]
    };
    assert_eq!(margins(&was), margins(&now));
    let props = next.blocks[0].as_paragraph().expect("paragraph");
    let cols = &props.section_end.as_ref().expect("a section").columns.cols;
    let total: f32 = cols.iter().map(|c| c.width_pt + c.space_pt).sum();
    assert!((total - (595.3 - 144.0)).abs() < 0.05, "{cols:?}");
    assert!((cols[0].width_pt / cols[1].width_pt - 132.0 / 300.0).abs() < 1e-3);
}

/// The paper it is printed on already is no change; one the margins leave no
/// room on is refused, whichever way it was to lie.
#[test]
fn a_paper_is_no_change_or_refused_where_it_must_be() {
    let doc = two_sections();
    let letter = PaperSize {
        width: 612.0,
        height: 792.0,
    };
    for block in [0, 1] {
        let same = doc.try_set_page_setup_at(at(block), &on(letter));
        assert!(matches!(same, Ok(None)), "{same:?}");
        let small = PaperSize {
            width: 150.0,
            height: 400.0,
        };
        let refused = doc.try_set_page_setup_at(at(block), &on(small));
        let refused = refused.expect_err("6 pt of text");
        let axis = [TextAreaAxis::Horizontal, TextAreaAxis::Vertical][block as usize];
        assert_eq!(refused.axis, axis);
    }
}
